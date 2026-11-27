use super::*;

fn example() -> Scenario {
    Scenario::parse(include_str!("../../examples/des-line.json")).unwrap()
}

#[test]
fn blocking_after_service_matches_the_hand_calculation() -> Result<()> {
    let mut scenario = example();
    for (capacity, blocked_ms) in [(0, 360_000), (1, 60_000)] {
        scenario.stages[0].buffer_capacity = capacity;
        let report = run(&scenario)?;
        let output: Vec<_> = report
            .events
            .iter()
            .filter(|event| event.kind == "good_output")
            .map(|event| event.at_ms)
            .collect();
        assert_eq!(output, [420_000, 720_000, 1_020_000]);
        assert_eq!(report.summary.nodes["m1"].blocked_ms, blocked_ms);
        assert_eq!(report.summary.buffer_peaks["first"], capacity);
    }
    Ok(())
}

#[test]
fn schedules_alternatives_and_waits_for_the_full_bom() -> Result<()> {
    let mut scenario = example();
    let mut alternative = scenario.stages[0].nodes[0].clone();
    alternative.id = "alt".into();
    scenario.stages[0].nodes.push(alternative);
    scenario.products.insert(
        "component".into(),
        Item {
            bom: BTreeMap::new(),
            route: Vec::new(),
        },
    );
    let part = scenario.products.get_mut("part").unwrap();
    part.bom.insert("component".into(), 2);
    part.route[0].consume_bom = true;
    scenario.inventory.insert("component".into(), 1);
    let waiting = run(&scenario)?;
    assert_eq!(waiting.summary.remaining[0].missing["component"], 1);
    assert_eq!(waiting.summary.inventory["component"], 1);
    scenario.deliveries.push(Delivery {
        product: "component".into(),
        at_ms: 10,
        quantity: 5,
    });
    let report = run(&scenario)?;
    assert_eq!(report.summary.good, 3);
    assert_eq!(report.summary.inventory["component"], 0);
    let starts: Vec<_> = report
        .events
        .iter()
        .filter(|event| event.kind == "operation_started")
        .take(2)
        .map(|event| (event.at_ms, event.node.as_deref()))
        .collect();
    assert_eq!(starts, [(10, Some("m1")), (10, Some("alt"))]);
    Ok(())
}

#[test]
fn zero_duration_scrap_and_bad_formula_are_well_defined() -> Result<()> {
    let mut scenario = example();
    *scenario.stages[0].nodes[0]
        .operations
        .get_mut("cut")
        .unwrap() = Operation {
        scrap_probability: Some(Number::Expression("1".into())),
        ..Operation::default()
    };
    let report = run(&scenario)?;
    assert_eq!(report.summary.end_ms, 0);
    assert_eq!(report.summary.good, 0);
    assert_eq!(report.summary.scrap, 3);
    scenario.stages[0].nodes[0]
        .operations
        .get_mut("cut")
        .unwrap()
        .scrap_probability = Some(Number::Expression("unknown_parameter".into()));
    assert!(scenario.validate().is_err());
    scenario.stages[0].nodes[0]
        .operations
        .get_mut("cut")
        .unwrap()
        .scrap_probability = Some(Number::Expression("1 / 0".into()));
    assert!(scenario.validate().is_err());
    Ok(())
}

#[test]
fn imports_only_completed_observations_and_repeats_sampled_run() -> Result<()> {
    let scenario = example();
    let sample = |end_tick| Sample {
        node: "machine".into(),
        instance: "instance".into(),
        product: "part".into(),
        start_tick: 0,
        end_tick,
        scrap: end_tick.map(|_| false),
    };
    let observations = ObservationFile {
        version: VERSION,
        scene: "scene".into(),
        engine_version: "version".into(),
        scene_sha256: "a".repeat(64),
        commands_sha256: None,
        ticks_per_second: 1000,
        horizon_ticks: 100,
        replications: vec![Replication {
            seed: "1".into(),
            samples: vec![sample(Some(20)), sample(Some(40)), sample(None)],
        }],
    };
    let mean = apply_observations(
        &scenario,
        observations.clone(),
        "machine".into(),
        "m1",
        "cut",
        SampleMode::Mean,
    )?;
    assert_eq!(run(&mean)?.summary.nodes["m1"].processing_ms, 90);
    let sampled = apply_observations(
        &scenario,
        observations.clone(),
        "machine".into(),
        "m1",
        "cut",
        SampleMode::Sample,
    )?;
    assert_eq!(
        run(&sampled)?.files()?.events,
        run(&sampled)?.files()?.events
    );
    assert!(
        apply_observations(
            &scenario,
            observations,
            "missing".into(),
            "m1",
            "cut",
            SampleMode::Sample
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn horizon_includes_its_events_and_accounts_for_work_in_progress() -> Result<()> {
    let mut scenario = example();
    scenario.stages[0].buffer_capacity = 0;
    scenario.horizon_ms = Some(240_000);
    scenario.orders[2].at_ms = 240_001;
    let report = run(&scenario)?;
    assert_eq!(report.summary.end_ms, 240_000);
    assert_eq!(report.summary.released, 2);
    assert_eq!(report.summary.good, 0);
    assert_eq!(report.summary.nodes["m1"].processing_ms, 240_000);
    assert_eq!(report.summary.nodes["m2"].processing_ms, 120_000);
    assert_eq!(report.summary.remaining[0].state, "processing");
    assert_eq!(report.summary.remaining[1].state, "blocked");
    assert_eq!(report.summary.remaining[2].state, "not_released");
    assert!(
        report
            .events
            .iter()
            .any(|event| event.at_ms == 240_000 && event.kind == "blocked")
    );
    Ok(())
}

#[test]
fn handoff_delay_and_receiver_availability_run_concurrently() -> Result<()> {
    let mut scenario = example();
    scenario.stages[0].buffer_capacity = 0;
    scenario.handoff_delays.push(HandoffDelay {
        product: "part".into(),
        from_node: "m1".into(),
        to_node: "m2".into(),
        min_ms: 60_000,
        evidence: None,
    });
    let report = run(&scenario)?;
    let finishes: Vec<_> = report
        .events
        .iter()
        .filter(|event| event.kind == "good_output")
        .map(|event| event.at_ms)
        .collect();
    assert_eq!(finishes, [480_000, 780_000, 1_080_000]);
    Ok(())
}

#[test]
fn selecting_another_node_cancels_the_old_handoff_wake() -> Result<()> {
    let mut scenario = example();
    scenario.orders.truncate(1);
    let mut alternative = scenario.stages[1].nodes[0].clone();
    alternative.id = "alternative".into();
    scenario.stages[1].nodes.push(alternative);
    scenario.handoff_delays.push(HandoffDelay {
        product: "part".into(),
        from_node: "m1".into(),
        to_node: "m2".into(),
        min_ms: 600_000,
        evidence: None,
    });
    let report = run(&scenario)?;
    assert!(
        report
            .events
            .iter()
            .any(|event| event.kind == "material_accepted"
                && event.node.as_deref() == Some("alternative"))
    );
    assert_eq!(report.summary.end_ms, 420_000);
    Ok(())
}
