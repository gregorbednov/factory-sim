use super::{editor::place_equipment, *};

fn example() -> Scenario {
    Scenario::parse(include_str!(concat!(env!("OUT_DIR"), "/des-line.planning.json"))).unwrap()
}

#[test]
fn operation_results_are_reusable_as_input_and_checked_in_routes() -> Result<()> {
    let mut editor = Editor {
        scenario: example(),
    };
    let editable = |name: &str| OperationDefinition {
        name: name.into(),
        ..Default::default()
    };
    editor.apply(Edit::SaveOperation {
        id: "cut".into(),
        definition: editable("Вальцовка"),
        new_input: "Вал".into(),
        new_output: "Вальцованный вал".into(),
    })?;
    let rolled = editor.scenario.operation_catalog["cut"]
        .output
        .clone()
        .unwrap();
    let raw = editor.scenario.operation_catalog["cut"]
        .input
        .clone()
        .unwrap();
    assert_ne!(raw, rolled);
    assert_eq!(editor.material_choices()[&rolled], "Вальцованный вал");
    editor.apply(Edit::SaveOperation {
        id: "finish".into(),
        definition: editable("Шлифовка"),
        new_input: "вальцованный вал".into(),
        new_output: "Шлифованный вал".into(),
    })?;
    assert_eq!(
        editor.scenario.operation_catalog["finish"].input.as_deref(),
        Some(rolled.as_str())
    );
    assert_eq!(editor.scenario.material_types.len(), 3);
    let roundtrip = Scenario::parse(&editor.json()?)?;
    assert_eq!(run(&roundtrip)?.summary.good, 3);
    editor
        .scenario
        .operation_catalog
        .get_mut("finish")
        .unwrap()
        .input = Some(raw);
    let error = editor.scenario.validate().unwrap_err().to_string();
    assert!(error.contains("Вальцованный вал") && error.contains("Шлифовка"));
    Ok(())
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
            supply: Supply::Stock,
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
fn setup_samples_are_separate_from_processing_and_replay_by_seed() -> Result<()> {
    let mut plan = routed_cut(false)?;
    plan.technology.as_mut().unwrap().nodes[1].equipment = Some("machine".into());
    let observations = ObservationFile::parse(&serde_json::json!({
        "version": VERSION, "scene":"shop", "engine_version":"test", "scene_sha256":"a".repeat(64),
        "ticks_per_second": 100, "horizon_ticks": 100,
        "replications": [
            {"seed":"1", "samples":[
                {"setup":true,"node":"machine","instance":"machine","product":"part","start_tick":2,"end_tick":5},
                {"node":"machine","instance":"item","product":"part","start_tick":5,"end_tick":10,"scrap":false}
            ]},
            {"seed":"2", "samples":[
                {"setup":true,"node":"machine","instance":"machine","product":"part","start_tick":0,"end_tick":9}
            ]},
            {"seed":"3", "samples":[
                {"setup":true,"node":"machine","instance":"machine","product":"part","start_tick":0}
            ]}
        ]
    }).to_string())?;
    let review = measurement_review::review(&plan, &observations);
    assert_eq!(review.machines.len(), 2);
    let setup = review.machines.iter().find(|m| m.setup).unwrap();
    assert_eq!((setup.completed, setup.unfinished, setup.mean_ms), (2, 1, Some(60.)));
    let choices: Vec<_> = review.machines.iter().map(|m| {
        let target = &review.targets[m.suggested.unwrap()];
        measurement_review::Choice {
            physical: m.physical.clone(),
            node: target.node.clone(),
            operation: target.operation.clone(),
            mode: SampleMode::Sample,
        }
    }).collect();
    let mut updated = measurement_review::apply(&plan, &observations, &choices, None)?;
    let mut delays = std::collections::BTreeSet::new();
    for seed in 1..=20 {
        updated.seed = seed;
        let summary = run(&updated)?.summary;
        let delay = summary.nodes["node-2"].setup_ms;
        assert_eq!(summary.end_ms, 50 + delay);
        assert_eq!(run(&updated)?.summary.end_ms, summary.end_ms);
        delays.insert(delay);
    }
    assert_eq!(delays, [30, 90].into_iter().collect());
    // Recorded setups own this field until the user switches to a manual value.
    let setup_key = |plan: &Scenario| planning::catalog(plan).inputs.into_iter()
        .find(|i| i.target.field == planning::Field::Setup && i.target.node == "node-2")
        .map(|i| i.target);
    assert!(setup_key(&updated).is_none());
    let mut manual = updated.clone();
    manual.technology.as_mut().unwrap().nodes[1].work.as_mut().unwrap().setup_samples_ms.clear();
    let target = setup_key(&manual).unwrap();
    planning::apply(&mut manual, target, planning::Law::Uniform { low: 55., high: 65. }, None)?;
    for seed in 1..=10 {
        manual.seed = seed;
        assert!((55..=65).contains(&run(&manual)?.summary.nodes["node-2"].setup_ms));
    }
    let measured = measurement_review::apply(&manual, &observations, &choices, None)?;
    assert!(setup_key(&measured).is_none());
    assert!(measured.technology.as_ref().unwrap().random_inputs.iter()
        .all(|r| r.target.field != planning::Field::Setup));
    let work = updated.technology.as_mut().unwrap().nodes[1].work.as_mut().unwrap();
    work.setup_samples_ms.push(0);
    assert!(updated.validate().is_err());
    Ok(())
}

#[test]
fn imports_only_completed_observations_and_repeats_sampled_run() -> Result<()> {
    let scenario = example();
    let sample = |end_tick| Sample {
        setup: false,
        node: "machine".into(),
        instance: "instance".into(),
        product: "part".into(),
        start_tick: 0,
        end_tick,
        scrap: end_tick.map(|_| false),
    };
    let observations = ObservationFile {
        robot_evidence: None,
        controllers: Vec::new(),
        version: VERSION,
        scene: "scene".into(),
        equipment_names: Default::default(),
        engine_version: "version".into(),
        scene_sha256: "a".repeat(64),
        commands_sha256: None,
        ticks_per_second: 1000,
        horizon_ticks: 100,
        replications: vec![Replication {
            conditions: None,
            failure: None,
            seed: "1".into(),
            samples: vec![sample(Some(20))],
        }, Replication {
            conditions: None,
            failure: Some(observations::ReplicationFailure {
                status: observations::FailureStatus::ControllerError,
                end_tick: 50,
                error: "PLC scan failed".into(),
            }),
            seed: "2".into(),
            samples: vec![sample(Some(40)), sample(None), Sample {node:"unfinished_only".into(), ..sample(None)}],
        }],
    };
    let mut routed=routed_cut(false)?;
    routed.technology.as_mut().unwrap().nodes[1].equipment=Some("machine".into());
    let review=measurement_review::review(&routed,&observations);
    let machine=&review.machines[0];
    assert_eq!((review.runs, review.failed_runs), (2, 1));
    assert_eq!((machine.completed,machine.unfinished,machine.mean_ms),(2,1,Some(30.)));
    let unfinished = &review.machines[1];
    assert_eq!((unfinished.completed, unfinished.unfinished), (0, 1));
    let serialized = serde_json::to_value(unfinished)?;
    for field in ["mean_ms", "min_ms", "max_ms"] {
        assert_eq!(serialized.get(field), Some(&serde_json::Value::Null));
    }
    let suggested=&review.targets[machine.suggested.unwrap()];
    let selected=measurement_review::Choice{physical:"machine".into(),node:suggested.node.clone(),operation:suggested.operation.clone(),mode:SampleMode::Mean};
    let updated=measurement_review::apply(&routed,&observations,&[selected],Some("Автоматизация"))?;
    assert_eq!(run(&updated)?.summary.end_ms,30);
    assert_eq!(run(&routed)?.summary.end_ms,1000);
    let calibrated=apply_observations(&routed_cut(false)?,observations.clone(),observations.replications[0].samples[0].node.clone(),"node-2","cut",SampleMode::Mean)?;
    assert_eq!(run(&calibrated)?.summary.end_ms,30);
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
        duration_unit: String::new(),
        product: "part".into(),
        from_node: "m1".into(),
        to_node: "m2".into(),
        min_ms: 60_000,
        evidence: None, measurement:None,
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
        duration_unit: String::new(),
        product: "part".into(),
        from_node: "m1".into(),
        to_node: "m2".into(),
        min_ms: 600_000,
        evidence: None, measurement:None,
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

fn parallel_assembly() -> Scenario {
    Scenario::parse(include_str!(concat!(env!("OUT_DIR"), "/des-assembly.planning.json"))).unwrap()
}

#[test]
fn assembly_joins_parallel_manufacturing_and_stock() -> Result<()> {
    let scenario = parallel_assembly();
    let report = run(&scenario)?;
    assert_eq!(report.summary.good, 1);
    assert_eq!(report.summary.components_good, 2);
    let starts: BTreeMap<_, _> = report
        .events
        .iter()
        .filter(|event| event.kind == "operation_started")
        .map(|event| (event.product.as_str(), event.at_ms))
        .collect();
    assert_eq!(
        starts,
        BTreeMap::from([("housing", 0), ("shaft", 0), ("gearbox", 5_000)])
    );
    assert_eq!(report.summary.end_ms, 7_000);

    let graph = Editor { scenario }.graph("gearbox")?;
    let assembly = graph
        .nodes
        .iter()
        .position(|node| node.label == "Сборка редуктора")
        .unwrap();
    assert_eq!(
        graph
            .edges
            .iter()
            .filter(|edge| edge[1] == assembly)
            .count(),
        3
    );
    assert!(
        graph
            .edges
            .iter()
            .all(|&[from, to]| graph.nodes[from].column < graph.nodes[to].column)
    );
    Ok(())
}

#[test]
fn manufactured_stock_is_reserved_and_scrap_keeps_assembly_pending() -> Result<()> {
    let mut scenario = parallel_assembly();
    scenario.inventory.insert("housing".into(), 1);
    scenario
        .operation_catalog
        .get_mut("turn")
        .unwrap()
        .scrap_probability = Some(Number::Fixed(1.0));
    let report = run(&scenario)?;
    assert_eq!(report.summary.good, 0);
    assert_eq!(report.summary.components_scrap, 1);
    assert_eq!(report.summary.remaining.len(), 1);
    assert_eq!(
        report.summary.remaining[0].missing,
        BTreeMap::from([("shaft".into(), 1)])
    );
    assert!(
        !report
            .events
            .iter()
            .any(|event| event.kind == "component_released" && event.product == "housing")
    );
    Ok(())
}

#[test]
fn one_machine_can_serve_consecutive_steps_but_cannot_overlap_operations() -> Result<()> {
    let mut scenario = example();
    for stage in &mut scenario.stages {
        stage.nodes[0].equipment = Some("shared-machine".into());
    }
    let mut one_cell = scenario.clone();
    let second = one_cell.stages.pop().unwrap().nodes.pop().unwrap();
    one_cell.stages[0].nodes[0]
        .operations
        .extend(second.operations);
    one_cell.products.get_mut("part").unwrap().route[1].stage = one_cell.stages[0].id.clone();
    assert_eq!(run(&one_cell)?.summary.good, 3);
    let report = run(&scenario)?;
    assert_eq!(report.summary.good, 3);
    let mut occupied = false;
    for event in report.events {
        match event.kind {
            "operation_started" => {
                assert!(!occupied);
                occupied = true;
            }
            "operation_completed" => {
                assert!(occupied);
                occupied = false;
            }
            _ => {}
        }
    }
    assert!(!occupied);
    Ok(())
}

#[test]
fn named_cells_keep_route_ids_and_generate_new_ids() -> Result<()> {
    let mut editor = Editor {
        scenario: example(),
    };
    assert_eq!(editor.scenario.stage_name("first"), "first");
    let original_nodes = editor.scenario.stages[0].nodes.len();
    editor.apply(Edit::SaveStage {
        id: Some("first".into()),
        name: " Вальцовка ".into(),
        capacity: 4,
        accumulator: None,
    })?;
    let reloaded = Scenario::parse(&editor.json()?)?;
    assert_eq!(reloaded.stages[0].id, "first");
    assert_eq!(reloaded.stage_name("first"), "Вальцовка");
    assert_eq!(reloaded.stages[0].buffer_capacity, 4);
    assert_eq!(reloaded.stages[0].nodes.len(), original_nodes);
    assert_eq!(reloaded.products["part"].route[0].stage, "first");
    assert!(
        editor
            .graph("part")?
            .nodes
            .iter()
            .any(|node| node.detail == "Вальцовка")
    );

    // The editor can open unfinished drafts, including references to missing cells.
    editor.scenario.products.get_mut("part").unwrap().route[0].stage = "cell-1".into();
    for capacity in [2, 0] {
        editor.apply(Edit::SaveStage {
            id: None,
            name: "Шлифовка".into(),
            capacity,
            accumulator: None,
        })?;
    }
    assert_eq!(editor.scenario.stages[2].id, "cell-2");
    assert_eq!(editor.scenario.stages[2].buffer_capacity, 2);
    assert_eq!(editor.scenario.stages[3].id, "cell-3");
    assert_eq!(editor.scenario.stage_name("cell-3"), "Шлифовка");
    Ok(())
}

#[test]
fn output_accumulator_link_keeps_its_own_capacity() -> Result<()> {
    use super::editor::AccumulatorBinding;
    use crate::project::Project;

    let mut project = Project::demo();
    let belt = project
        .parts
        .iter_mut()
        .find(|part| part.supports_accumulation())
        .unwrap();
    let id = belt.id.clone();
    belt.accumulator_capacity = Some(3);
    let mut editor = Editor {
        scenario: example(),
    };
    let save = |capacity, accumulator| Edit::SaveStage {
        id: Some("first".into()),
        name: "Вальцовка".into(),
        capacity,
        accumulator,
    };
    editor.apply(save(
        2,
        Some(AccumulatorBinding {
            part: Some(id.clone()),
        }),
    ))?;
    editor.apply(save(3, None))?;
    assert_eq!(
        editor.scenario.stages[0].output_accumulator.as_deref(),
        Some(id.as_str())
    );
    editor.apply(save(2, None))?;
    project.production_model = Some(editor.scenario.clone());
    let document = serde_json::to_string(&project)?;
    let mut reopened: Project = serde_json::from_str(&document)?;
    reopened.validate()?;
    let mut reopened_editor = Editor {
        scenario: reopened.production_model.clone().unwrap(),
    };
    let stage = &reopened_editor.scenario.stages[0];
    assert_eq!(stage.output_accumulator.as_deref(), Some(id.as_str()));
    assert_eq!(stage.buffer_capacity, 2);
    assert_eq!(
        reopened
            .parts
            .iter()
            .find(|part| part.id == id)
            .unwrap()
            .accumulator_capacity,
        Some(3)
    );

    assert!(reopened.remove_part(&id));
    assert!(reopened.part_id_reserved(&id));
    assert_eq!(
        reopened.production_model.unwrap().stages[0]
            .output_accumulator
            .as_deref(),
        Some(id.as_str())
    );
    reopened_editor.apply(save(2, Some(AccumulatorBinding { part: None })))?;
    assert!(
        reopened_editor.scenario.stages[0]
            .output_accumulator
            .is_none()
    );
    Ok(())
}

#[test]
fn new_equipment_reserves_scene_and_des_ids() -> Result<()> {
    use crate::project::Project;

    let mut project = Project::demo();
    place_equipment(
        &mut project,
        "equipment-1",
        "Existing machine".into(),
        Placement::Machine,
    )?;
    let mut stored = example();
    stored.stages[0].nodes[0].id = "equipment-2".into();
    project.production_model = Some(stored);
    let mut editor = Editor {
        scenario: example(),
    };
    editor.scenario.stages[0].nodes[0].id = "equipment-3".into();
    editor.scenario.stages[0].nodes[0].equipment = Some("equipment-4".into());

    let (project, first) =
        editor.with_new_equipment(&project, " ", "Станок", Placement::Machine)?;
    assert_eq!(first, "equipment-5");
    assert_eq!(project.parts.last().unwrap().name, "Станок 5");
    let (project, second) =
        editor.with_new_equipment(&project, " Станок 5 ", "Станок", Placement::Machine)?;
    assert_eq!(second, "equipment-6");
    assert_eq!(project.parts.last().unwrap().name, "Станок 5");
    assert!(
        editor
            .equipment_rows(Some(&project))
            .iter()
            .any(|row| row.id == first && row.on_stand && row.stage.is_none())
    );
    Ok(())
}

#[test]
fn equipment_assignment_changes_des_before_explicit_recipe_activation() -> Result<()> {
    use crate::project::{PartKind, Project};

    let mut project = Project::demo();
    let old_parts = project.parts.len();
    let station = "route-editor-machine";
    place_equipment(
        &mut project,
        station,
        "Route editor machine".into(),
        Placement::Machine,
    )?;
    assert_eq!(project.parts.len(), old_parts + 1);
    let added = project.parts.last().unwrap();
    assert!(
        project.parts[..old_parts]
            .iter()
            .all(|other| (0..3).any(|axis| other.position[axis] != added.position[axis]))
    );
    let before = match &added.kind {
        PartKind::Machine { machine } => machine.output.clone(),
        _ => unreachable!(),
    };
    let mut editor = Editor {
        scenario: parallel_assembly(),
    };
    editor.apply(Edit::Assign {
        stage: "cutting".into(),
        equipment: station.into(),
        operation: "cut".into(),
        duration_ms: Some(Number::Fixed(20.0)),
        scrap_probability: None,
    })?;
    assert_eq!(editor.scenario.stages[0].nodes.len(), 2);
    editor.scenario.stages[0].nodes.swap(0, 1);
    let report = run(&editor.scenario)?;
    assert!(
        report.events.iter().any(
            |event| event.kind == "operation_started" && event.node.as_deref() == Some(station)
        )
    );
    assert!(project.active_operations.is_empty());
    let PartKind::Machine { machine } = &project.parts.last().unwrap().kind else {
        unreachable!()
    };
    assert_eq!(machine.output, before);
    activate_operation(&mut project, &editor, "cutting", station, "cut")?;
    let PartKind::Machine { machine } = &project.parts.last().unwrap().kind else {
        unreachable!()
    };
    assert_eq!(machine.output, "housing");
    assert_eq!(machine.input, "sheet");
    assert_eq!(project.active_operations[station], "cut");
    Ok(())
}

#[test]
fn graph_targets_insert_and_reorder_steps_in_their_component_branch() -> Result<()> {
    let mut editor = Editor {
        scenario: parallel_assembly(),
    };
    let graph = editor.graph("gearbox")?;
    let cut = graph
        .nodes
        .iter()
        .find(|node| node.label == "Раскрой корпуса")
        .unwrap();
    let target = cut.target.as_ref().unwrap();
    assert_eq!(target.product, "housing");
    assert_eq!(target.index, 0);
    assert_eq!(
        graph
            .nodes
            .iter()
            .find(|node| node.label == "housing" && node.kind == "output")
            .unwrap()
            .target
            .as_ref()
            .unwrap()
            .index,
        1
    );
    editor.apply(Edit::InsertStep {
        product: target.product.clone(),
        before: target.index,
        stage: "turning".into(),
        operation: "turn".into(),
        consume_bom: false,
    })?;
    assert_eq!(
        editor.scenario.products["housing"].route[0].operation,
        "turn"
    );
    editor.apply(Edit::MoveStep {
        product: "housing".into(),
        index: 1,
        to: 0,
    })?;
    assert_eq!(
        editor.scenario.products["housing"].route[0].operation,
        "cut"
    );
    assert_eq!(editor.scenario.products["gearbox"].route.len(), 1);
    assert_eq!(editor.scenario.products["shaft"].route.len(), 1);
    let graph = editor.graph("gearbox")?;
    assert!(
        graph
            .edges
            .iter()
            .all(|&[from, to]| graph.nodes[from].column < graph.nodes[to].column)
    );
    Ok(())
}

#[test]
fn equipment_first_route_keeps_alternatives_and_reports_a_missing_executor() -> Result<()> {
    let mut editor = Editor {
        scenario: example(),
    };
    for (id, name, input, output) in [
        ("cut", "Вальцовка", "Вал", "Вальцованный вал"),
        ("finish", "Шлифовка", "Вальцованный вал", "Шлифованный вал"),
    ] {
        editor.apply(Edit::SaveOperation {
            id: id.into(),
            definition: OperationDefinition {
                name: name.into(),
                ..Default::default()
            },
            new_input: input.into(),
            new_output: output.into(),
        })?;
    }
    let mut project = crate::examples::PRODUCTION_CELL.project()?;
    place_equipment(
        &mut project,
        "roller-2",
        "Вальцовочный станок № 2".into(),
        Placement::Machine,
    )?;
    let rows = editor.equipment_rows(Some(&project));
    assert!(
        rows.iter()
            .any(|row| row.id == "roller-2" && row.stage.is_none() && row.on_stand)
    );
    assert!(rows.iter().any(|row| row.id == "m1" && !row.on_stand));

    let assign = |equipment: &str| Edit::Assign {
        stage: "first".into(),
        equipment: equipment.into(),
        operation: "cut".into(),
        duration_ms: Some(Number::Fixed(100_000.0)),
        scrap_probability: None,
    };
    editor.apply(assign("roller-2"))?;
    assert!(
        editor
            .equipment_rows(Some(&project))
            .iter()
            .any(|row| row.id == "roller-2" && row.stage.as_deref() == Some("first"))
    );
    let check = |editor: &Editor| {
        let graph = editor.graph("part").unwrap();
        let first = graph
            .nodes
            .into_iter()
            .find_map(|node| (node.label == "Вальцовка").then_some(node.step).flatten())
            .unwrap();
        assert_eq!(first.input.as_deref(), Some("Вал"));
        assert_eq!(first.output.as_deref(), Some("Вальцованный вал"));
        first
    };
    assert_eq!(check(&editor).executors, 2);
    assert_eq!(editor.affected_routes("first", "cut")[0].index, 0);
    assert_eq!(run(&editor.scenario)?.summary.good, 3);
    for node in ["m1", "roller-2"] {
        editor.apply(Edit::Unassign {
            stage: "first".into(),
            node: node.into(),
            operation: "cut".into(),
        })?;
    }
    assert!(check(&editor).missing_executor);
    assert!(
        editor
            .scenario
            .validate()
            .unwrap_err()
            .to_string()
            .contains("step 1 (Вальцовка)")
    );
    editor.apply(assign("roller-2"))?;
    assert!(check(&editor).issue.is_none());
    assert_eq!(run(&editor.scenario)?.summary.good, 3);
    Ok(())
}

#[test]
fn creation_with_assignment_is_atomic_when_the_cell_is_missing() -> Result<()> {
    let mut editor = Editor {
        scenario: example(),
    };
    let before = editor.json()?;
    let invalid = Edit::SaveAndAssign {
        id: "test-operation".into(),
        definition: OperationDefinition {
            name: "Test operation".into(),
            ..Default::default()
        },
        new_input: "Raw input".into(),
        new_output: "Result".into(),
        stage: "missing-cell".into(),
        equipment: "m1".into(),
    };
    assert!(editor.apply(invalid).is_err());
    assert_eq!(editor.json()?, before);
    Ok(())
}

#[test]
fn technology_runs_one_to_many_through_storage_and_assembly_without_cells() -> Result<()> {
    use super::technology::{Change, Direction, Endpoint, Kind, Link};

    let mut editor = Editor::parse(
        r#"{"version":1,"name":"Technology","products":{},"stages":[],"orders":[]}"#,
    )?;
    let mut add = |node_kind, name: &str| {
        editor.apply(Edit::Technology {
            edit: Change::Add {
                node_kind,
                name: name.into(),
                equipment: None,
                position: [0.0, 0.0],
            },
        })
    };
    add(Kind::Source, "Source")?;
    add(Kind::Machine, "Cut")?;
    add(Kind::Buffer, "Storage")?;
    add(Kind::Assembly, "Assemble")?;
    add(Kind::Sink, "Consumer")?;
    let graph = editor.scenario.technology.as_mut().unwrap();
    graph.nodes[0].releases = 4;
    graph.nodes[0].ports[0].product = "blank".into();
    let cut = &mut graph.nodes[1];
    cut.recipes[0].duration_ms = 10;
    cut.ports[0].product = "blank".into();
    cut.ports[1].product = "left".into();
    let mut right = cut.new_port(Direction::Output);
    right.product = "right".into();
    cut.ports.push(right);
    let buffer = &mut graph.nodes[2];
    buffer.ports[0].product = "left".into();
    buffer.ports[0].fill = Some(7000);
    buffer.ports[1].product = "left".into();
    let mut other = buffer.new_port(Direction::Input);
    other.product = "right".into();
    other.fill = Some(3000);
    buffer.ports.push(other);
    let mut other = buffer.new_port(Direction::Output);
    other.product = "right".into();
    buffer.ports.push(other);
    let assembly = &mut graph.nodes[3];
    assembly.recipes[0].duration_ms = 100;
    for (i, product) in ["left", "right", "result"].into_iter().enumerate() {
        assembly.ports[i].product = product.into();
    }
    graph.nodes[4].ports[0].product = "result".into();
    let connect = |n1, p1, n2, p2| Change::Connect {
        link: Link {
            from: Endpoint {
                node: format!("node-{n1}"),
                port: format!("port-{p1}"),
            },
            to: Endpoint {
                node: format!("node-{n2}"),
                port: format!("port-{p2}"),
            },
        },
    };
    assert!(
        editor
            .apply(Edit::Technology {
                edit: connect(1, 1, 3, 1)
            })
            .is_err()
    );
    for change in [
        connect(1, 1, 2, 1),
        connect(2, 2, 3, 1),
        connect(2, 3, 3, 3),
        connect(3, 2, 4, 1),
        connect(3, 4, 4, 2),
        connect(4, 3, 5, 1),
    ] {
        editor.apply(Edit::Technology { edit: change })?;
    }
    let scenario = Scenario::parse(&editor.json()?)?;
    assert!(scenario.stages.is_empty());
    let report = run(&scenario)?;
    assert_eq!(report.summary.released, 4);
    assert_eq!(report.summary.good, 4);
    assert_eq!(report.summary.end_ms, 410);
    assert_eq!(report.summary.accumulator_peaks["node-3"], 10_000);
    assert!(report.summary.nodes["node-2"].blocked_ms > 0);
    assert!(report.summary.remaining.is_empty());
    assert!(
        report
            .events
            .iter()
            .any(|event| event.kind == "buffer_released" && event.product == "right")
    );
    let mut maintained = scenario.clone();
    maintained.technology.as_mut().unwrap().nodes[1]
        .maintenance
        .push(technology::Maintenance {
            duration_unit: String::new(),
            start_ms: 0,
            end_ms: 200,
        });
    let delayed = run(&maintained)?;
    assert_eq!((delayed.summary.good, delayed.summary.end_ms), (4, 610));
    assert_eq!(delayed.summary.nodes["node-2"].maintenance_ms, 200);
    Ok(())
}

#[test]
fn technology_rejects_cycles_and_keeps_existing_links() -> Result<()> {
    use super::technology::{Change, Endpoint, Kind, Link};
    let mut editor = Editor::parse(
        r#"{"version":1,"name":"Technology","products":{},"stages":[],"orders":[]}"#,
    )?;
    for _ in 0..2 {
        editor.apply(Edit::Technology {
            edit: Change::Add {
                node_kind: Kind::Machine,
                name: "Machine".into(),
                equipment: None,
                position: [0.0, 0.0],
            },
        })?;
    }
    let link = |first, second| Link {
        from: Endpoint {
            node: format!("node-{first}"),
            port: "port-2".into(),
        },
        to: Endpoint {
            node: format!("node-{second}"),
            port: "port-1".into(),
        },
    };
    editor.apply(Edit::Technology {
        edit: Change::Connect { link: link(1, 2) },
    })?;
    assert!(
        editor
            .apply(Edit::Technology {
                edit: Change::Connect { link: link(2, 1) }
            })
            .is_err()
    );
    assert_eq!(editor.scenario.technology.unwrap().links, vec![link(1, 2)]);
    Ok(())
}

fn routed_cut(assembly: bool) -> Result<Scenario> {
    use super::technology::{
        Change, Endpoint, Kind, Link, Recipe,
        network::{
            Assignment, Edit as NetworkEdit, MaterialLink, Operation, PortRef, Route, Step, Target,
        },
    };
    let mut editor =
        Editor::parse(r#"{"version":1,"name":"Layered","products":{},"stages":[],"orders":[]}"#)?;
    let mut apply = |edit| editor.apply(Edit::Technology { edit });
    apply(Change::Start)?;
    for (kind, name) in [
        (Kind::Source, "Feed"),
        (Kind::Machine, "Cut"),
        (Kind::Buffer, "Small"),
        (Kind::Buffer, "Large"),
        (
            if assembly { Kind::Assembly } else { Kind::Sink },
            "Receiver",
        ),
        (Kind::Sink, "Consumer"),
    ] {
        apply(Change::Add {
            node_kind: kind,
            name: name.into(),
            equipment: None,
            position: [0.0, 0.0],
        })?;
    }
    let edge = |a, b| Change::Connect {
        link: Link {
            from: Endpoint {
                node: format!("node-{a}"),
                port: if a == 1 { "port-1" } else { "port-2" }.into(),
            },
            to: Endpoint {
                node: format!("node-{b}"),
                port: "port-1".into(),
            },
        },
    };
    for change in [edge(1, 2), edge(2, 3), edge(2, 4), edge(3, 5), edge(4, 5)] {
        apply(change)?;
    }
    if assembly {
        apply(edge(5, 6))?;
    }
    let mut network = |edit| apply(Change::Network { edit });
    for (op, equipment, is_assembly) in [("cut", "node-2", false), ("join", "node-5", true)] {
        if is_assembly && !assembly {
            continue;
        }
        network(NetworkEdit::SaveOperation {
            operation: Operation {
                recipe: Recipe::new(op.into(), op.into()),
                assembly: is_assembly,
            },
        })?;
        network(NetworkEdit::Assign {
            assignment: Assignment {
                equipment: equipment.into(),
                operation: op.into(),
            },
            enabled: true,
        })?;
    }
    let steps = [
        Step {
            id: "feed".into(),
            target: Target::Source("node-1".into()),
            pairs: 1,
            position: [0.0, 0.0],
        },
        Step {
            id: "cut".into(),
            target: Target::Operation("cut".into()),
            pairs: 1,
            position: [0.0, 0.0],
        },
        Step {
            id: "receive".into(),
            target: if assembly {
                Target::Operation("join".into())
            } else {
                Target::Sink("node-5".into())
            },
            pairs: 1,
            position: [0.0, 0.0],
        },
        Step {
            id: "sink".into(),
            target: Target::Sink("node-6".into()),
            pairs: 1,
            position: [0.0, 0.0],
        },
    ];
    let arrow = |id: &str, from: &str, to: &str, product: &str| MaterialLink {
        id: id.into(),
        from: PortRef {
            step: from.into(),
            pair: 0,
        },
        to: PortRef {
            step: to.into(),
            pair: 0,
        },
        product: product.into(),
        quantity: 1,
    };
    let mut route = Route {
        id: "map".into(),
        name: "Route".into(),
        releases: 1,
        interval_ms: 0,
        steps: steps
            .into_iter()
            .take(if assembly { 4 } else { 3 })
            .collect(),
        links: vec![
            arrow("raw", "feed", "cut", "blank"),
            arrow("left", "cut", "receive", "left"),
            arrow("right", "cut", "receive", "right"),
        ],
    };
    if assembly {
        route
            .links
            .push(arrow("product", "receive", "sink", "part"));
    }
    network(NetworkEdit::SaveRoute { route })?;
    Ok(editor.scenario)
}

#[test]
fn route_cards_roundtrip_without_affecting_execution() -> Result<()> {
    use super::technology::{
        Change, MaterialRecord,
        network::{Edit as Net, RouteViewEdit as View},
    };
    fn edit(model: &mut Scenario, command: View) -> Result<()> {
        model.technology.as_mut().unwrap().apply(Change::Network {
            edit: Net::RouteView { edit: command },
        })
    }
    let mut model = routed_cut(true)?;
    let base = run(&model)?;
    let summary = serde_json::to_value(&base.summary)?;
    let events = serde_json::to_value(&base.events)?;
    let graph = model.technology.as_mut().unwrap();
    for (node, name, product) in [(0, "Blank", "blank"), (5, "Finished", "part")] {
        graph.nodes[node].materials.push(MaterialRecord {
            id: "material-1".into(),
            name: name.into(),
            product: Some(product.into()),
        });
    }
    // An unwired fourth record must not turn an otherwise executable DES into an incomplete one.
    graph.nodes[0].materials.push(MaterialRecord {
        id: "unused".into(),
        name: "Unused".into(),
        product: Some("spare".into()),
    });
    let before = serde_json::to_value(&graph.system.as_ref().unwrap().routes)?;
    edit(&mut model, View::Sync)?;
    let system = model.technology.as_ref().unwrap().system.as_ref().unwrap();
    let view = system.route_view.as_ref().unwrap();
    assert_eq!(view.drafts.len(), 1);
    let link = &system.routes[0].links[0];
    let from = view.link_card(link, true).unwrap().id.clone();
    let to = view.link_card(link, false).unwrap().id.clone();
    edit(&mut model, View::Clone { card: from.clone() })?;
    let system = model.technology.as_ref().unwrap().system.as_ref().unwrap();
    let view = system.route_view.as_ref().unwrap();
    let clone = view
        .cards
        .iter()
        .find(|c| c.id != from && c.step == "feed")
        .unwrap()
        .id
        .clone();
    assert_eq!(
        view.link_card(&system.routes[0].links[0], true).unwrap().id,
        from
    );
    edit(
        &mut model,
        View::Move {
            card: clone.clone(),
            position: [600.0, 800.0],
        },
    )?;
    edit(&mut model, View::Remove { card: from })?;
    let system = model.technology.as_ref().unwrap().system.as_ref().unwrap();
    assert_eq!(
        system
            .route_view
            .as_ref()
            .unwrap()
            .link_card(&system.routes[0].links[0], true)
            .unwrap()
            .id,
        clone
    );
    edit(&mut model, View::Remove { card: clone })?;
    edit(&mut model, View::Remove { card: to })?;
    let bytes = crate::factory::encode(
        crate::factory::Kind::Project,
        serde_json::json!({
            "version": 1, "name": "Test", "parts": [], "production_model": model,
        }),
    )?;
    let mut model: Scenario = serde_json::from_value(crate::factory::Reader::new(&bytes)?.plan()?)?;
    let system = model.technology.as_ref().unwrap().system.as_ref().unwrap();
    let view = system.route_view.as_ref().unwrap();
    assert!(view.link_card(&system.routes[0].links[0], true).is_none());
    assert!(view.link_card(&system.routes[0].links[0], false).is_none());
    edit(
        &mut model,
        View::Restore {
            step: "feed".into(),
        },
    )?;
    edit(&mut model, View::Restore { step: "cut".into() })?;
    let system = model.technology.as_ref().unwrap().system.as_ref().unwrap();
    let view = system.route_view.as_ref().unwrap();
    assert!(view.link_card(&system.routes[0].links[0], true).is_some());
    assert!(view.link_card(&system.routes[0].links[0], false).is_some());
    assert_eq!(serde_json::to_value(&system.routes)?, before);
    let after = run(&model)?;
    assert_eq!(serde_json::to_value(&after.summary)?, summary);
    assert_eq!(serde_json::to_value(&after.events)?, events);
    Ok(())
}

#[test]
fn removing_the_only_arrow_demotes_its_new_steps_and_restores_des() -> Result<()> {
    use super::technology::{
        Change, MaterialRecord, Recipe,
        network::{Assignment, Edit as Net, MaterialLink, Operation, PortRef, RouteViewEdit as View, Target},
    };
    let mut model = routed_cut(true)?;
    let base = run(&model)?;
    let evidence = (serde_json::to_value(&base.summary)?, serde_json::to_value(&base.events)?);
    let graph = model.technology.as_mut().unwrap();
    let record = |id: &str, product: &str| MaterialRecord {
        id: id.into(), name: id.into(), product: Some(product.into()),
    };
    graph.nodes[0].materials = vec![record("blank", "blank"), record("extra", "extra")];
    graph.nodes[5].materials = vec![record("part", "part")];
    let apply = |graph: &mut technology::Technology, edit| graph.apply(Change::Network { edit });
    apply(graph, Net::SaveOperation { operation: Operation { recipe: Recipe::new("extra-op".into(), "Extra".into()), assembly: false } })?;
    apply(graph, Net::Assign { assignment: Assignment { operation: "extra-op".into(), equipment: "node-2".into() }, enabled: true })?;
    apply(graph, Net::RouteView { edit: View::Sync })?;
    let system = graph.system.as_ref().unwrap();
    let view = system.route_view.as_ref().unwrap();
    let card = |is_source| view.cards.iter().find(|c| view.drafts.get(&c.step)
        .is_some_and(|s| matches!(s.target, Target::Source(_)) == is_source)).unwrap().clone();
    let (from, to) = (card(true), card(false));
    let saved_route = serde_json::to_value(&system.routes)?;
    let link = MaterialLink { id: "detachable".into(),
        from: PortRef { step: from.step.clone(), pair: 0 },
        to: PortRef { step: to.step.clone(), pair: 0 }, product: "extra".into(), quantity: 1 };
    apply(graph, Net::RouteView { edit: View::Connect { link, from_card: from.id.clone(), to_card: to.id.clone() } })?;
    let bytes = serde_json::to_string(&model)?;
    let mut model: Scenario = serde_json::from_str(&bytes)?;
    let graph = model.technology.as_mut().unwrap();
    let mut route = graph.system.as_ref().unwrap().presentation_route().unwrap();
    assert!(route.steps.iter().any(|s| s.id == to.step));
    route.links.retain(|l| l.id != "detachable");
    apply(graph, Net::SaveRoute { route })?;
    let system = graph.system.as_ref().unwrap();
    let view = system.route_view.as_ref().unwrap();
    for card in [from, to] {
        assert!(view.drafts.contains_key(&card.step));
        assert!(view.cards.iter().any(|c| c.id == card.id && c.position == card.position));
    }
    assert_eq!(serde_json::to_value(&system.routes)?, saved_route);
    let after = run(&model)?;
    assert_eq!((serde_json::to_value(&after.summary)?, serde_json::to_value(&after.events)?), evidence);
    Ok(())
}

#[test]
fn route_delete_removes_record_and_arrows_but_not_equipment_or_library() -> Result<()> {
    use super::technology::{
        Change, MaterialRecord,
        network::{Edit as Net, RouteViewEdit as View},
    };
    let mut model = routed_cut(true)?;
    let graph = model.technology.as_mut().unwrap();
    graph.nodes[0].materials.push(MaterialRecord {
        id: "blank-record".into(),
        name: String::new(),
        product: Some("blank".into()),
    });
    graph.nodes[5].materials.push(MaterialRecord {
        id: "part-record".into(),
        name: String::new(),
        product: Some("part".into()),
    });
    model.material_types.insert("blank".into(), "Blank".into());
    model.material_types.insert("part".into(), "Part".into());
    let mut editor = Editor::parse(&serde_json::to_string(&model)?)?;
    let apply = |editor: &mut Editor, edit| {
        editor.apply(Edit::Technology {
            edit: Change::Network {
                edit: Net::RouteView { edit },
            },
        })
    };
    apply(&mut editor, View::Sync)?;
    let impact = editor.route_delete_impact("feed")?;
    assert_eq!(impact["impact"]["links"], serde_json::json!(["raw"]));
    apply(
        &mut editor,
        View::Delete {
            step: "feed".into(),
        },
    )?;
    assert_eq!(editor.scenario.material_types["blank"], "Blank");
    let graph = editor.scenario.technology.as_ref().unwrap();
    assert_eq!(graph.nodes[0].id, "node-1");
    assert!(graph.nodes[0].materials.is_empty());
    assert_eq!(graph.nodes[5].materials.len(), 1);
    assert_eq!(graph.links.len(), 6);
    let system = graph.system.as_ref().unwrap();
    assert!(system.routes[0].steps.iter().all(|step| step.id != "feed"));
    assert!(system.routes[0].links.iter().all(|link| link.id != "raw"));
    Ok(())
}

#[test]
fn route_delete_previews_all_visits_and_assignments_and_protects_the_output_plan() -> Result<()> {
    use super::technology::{
        Change, Kind, MaterialRecord,
        network::{Assignment, Edit as Net, RouteViewEdit as View},
    };
    let mut model = routed_cut(true)?;
    model.target_good = Some(1);
    model.output_plan = Some(OutputPlan {
        execution: None,
        reserve: None,
        route: "map".into(),
        mode: OutputMode::Fixed,
    });
    let graph = model.technology.as_mut().unwrap();
    for (index, product) in [(0, "blank"), (5, "part")] {
        graph.nodes[index].materials.push(MaterialRecord {
            id: "material".into(),
            name: product.into(),
            product: Some(product.into()),
        });
    }
    graph.apply(Change::Add {
        node_kind: Kind::Machine,
        name: "Second center".into(),
        equipment: None,
        position: [200.0, 300.0],
    })?;
    let system = graph.system.as_mut().unwrap();
    system.assignments.push(Assignment {
        operation: "cut".into(),
        equipment: "node-7".into(),
    });
    let mut repeated = system.routes[0].steps[1].clone();
    repeated.id = "cut-again".into();
    system.routes[0].steps.push(repeated);
    let mut editor = Editor::parse(&serde_json::to_string(&model)?)?;
    let apply = |editor: &mut Editor, command| {
        editor.apply(Edit::Technology {
            edit: Change::Network {
                edit: Net::RouteView { edit: command },
            },
        })
    };
    apply(&mut editor, View::Sync)?;
    let impact = editor.route_delete_impact("cut")?;
    assert_eq!(
        impact["impact"]["steps"],
        serde_json::json!(["cut", "cut-again"])
    );
    assert_eq!(impact["impact"]["assignments"].as_array().unwrap().len(), 2);
    assert!(!impact["blockers"].as_array().unwrap().is_empty());
    let unchanged = editor.json()?;
    assert!(apply(&mut editor, View::Delete { step: "cut".into() }).is_err());
    assert_eq!(editor.json()?, unchanged);
    editor.scenario.output_plan = None;
    apply(&mut editor, View::Delete { step: "cut".into() })?;
    let graph = editor.scenario.technology.as_ref().unwrap();
    let system = graph.system.as_ref().unwrap();
    assert!(system.operation("cut").is_some());
    assert!(system.assignments.iter().all(|a| a.operation != "cut"));
    assert!(
        system.routes[0]
            .steps
            .iter()
            .all(|s| !s.id.starts_with("cut"))
    );
    assert_eq!(graph.nodes.len(), 7);
    Ok(())
}

#[test]
fn accepted_transfer_norm_delays_delivery_on_a_routed_line() -> Result<()> {
    let mut model = routed_cut(false)?;
    let base = run(&model)?.summary.end_ms;
    let options = measurement_review::travel_targets(&model);
    let input = options
        .iter()
        .find(|t| t.from == "node-1" && t.to == "node-2")
        .unwrap();
    measurement_review::set_travel_norm(&mut model, &input.from, &input.to, &input.product, 350,None, "s".into())?;
    let result = run(&model)?;
    assert_eq!(result.summary.end_ms, base + 350);
    assert_eq!(
        result
            .events
            .iter()
            .find(|e| e.kind == "operation_started")
            .unwrap()
            .at_ms,
        350
    );
    Ok(())
}

#[test]
fn shift_changeover_and_maintenance_determine_the_promised_date() -> Result<()> {
    use technology::workforce::{MachineWork,Workplace,SetupMode,Role};
    use crate::production::{Calendar,Shift};
    // Friday 15:30. A 90-minute setup occupies 30 minutes before shift end,
    // then one hour after the scheduled Monday 08:00–09:00 maintenance.
    const M:u64=60_000;
    let mut s=routed_cut(false)?;
    let g=s.technology.as_mut().unwrap();
    let mut p=Workplace::default();
    p.clock.start=Some("2026-12-04T15:30:00".parse()?);
    p.clock.calendars.insert("Рабочие дни".into(),Calendar{weekly:vec![Shift {breaks: vec![],days:vec![1,2,3,4,5],start_minute:480,end_minute:960}],overrides:Default::default()});
    p.clock.calendars.insert("ТО".into(), Calendar{weekly:vec![Shift {breaks: vec![],days:vec![1],start_minute:480,end_minute:525}],overrides:Default::default()});
    p.crews.iter_mut().find(|c|c.role==Role::Operator).unwrap().calendar="Рабочие дни".into();
    g.workplace=Some(p);
    let monday=(64*60+30)*M;
    g.nodes[1].maintenance=vec![technology::Maintenance{duration_unit: String::new(),start_ms:monday+30*M,end_ms:monday+60*M}];
    g.nodes[1].work=Some(MachineWork{setup:SetupMode::Manual,setup_ms:90*M,maintenance_calendar:"ТО".into(),..Default::default()});
    let manual=run(&s)?;
    assert_eq!(manual.summary.nodes["node-2"].setup_ms,90*M);
    assert_eq!(manual.summary.end_ms,monday+120*M+1000);
    assert_eq!(manual.summary.nodes["node-2"].maintenance_ms,60*M);
    assert_eq!(manual.events.iter().filter(|e| e.kind=="maintenance_started").map(|e|e.at_ms).collect::<Vec<_>>(), [monday]);
    assert!(manual.events.iter().any(|e|e.kind=="waiting_operator"));
    let g=s.technology.as_mut().unwrap();
    g.nodes[1].work.as_mut().unwrap().setup=SetupMode::Automatic;
    g.system.as_mut().unwrap().routes[0].releases=2;
    let auto=run(&s)?;
    assert_eq!(auto.summary.nodes["node-2"].setup_ms,90*M);
    assert_eq!(auto.summary.end_ms,90*M+2000);
    Ok(())
}

#[test]
fn admission_keeps_prior_orders_and_compares_alternate_lines() -> Result<()> {
    let model=routed_cut(false)?;
    let proposal=admission::Request{order:portfolio::Order{route:"map".into(),sink:"node-5".into(),product:"left".into(),quantity:1,deadline_work:None,deadline_ms:1200},at_ms:0,reliability_pct:80.,trials:50,budget:32,capacity_limit:1};
    let check=admission::check(&model,&proposal,||Ok(()))?;
    assert!(check[0].confirmed,"{}",check[0].evidence);
    assert!(model.portfolio.is_none());
    let late = admission::Request { at_ms: 500, ..proposal.clone() };
    let checked = admission::check(&model, &late, || Ok(()))?;
    assert!(!checked[0].confirmed, "A first order cannot start before it is proposed");
    assert!(checked[0].after.as_ref().unwrap().timeline.iter().all(|e| e.start >= late.at_ms));
    let mut accepted=Scenario::parse(&admission::accept(&model,check[0].replay.as_ref().unwrap())?)?;
    admission::variant(&mut accepted,"Вторая линия",true)?;
    let second=admission::check(&accepted,&proposal,||Ok(()))?;
    assert_eq!(second.len(),2);
    for r in &second {
        assert!(!r.confirmed);
        assert_eq!(r.before.as_ref().unwrap().all,50);
        assert_eq!(r.after.as_ref().unwrap().each.len(),2);
    }
    let later=admission::Request{order:portfolio::Order{deadline_ms:3000,..proposal.order.clone()},at_ms:500,..proposal};
    let checked=admission::check(&accepted,&later,||Ok(()))?;
    assert!(checked[0].confirmed,"{}",checked[0].evidence);
    let next=Scenario::parse(&admission::accept(&accepted,checked[0].replay.as_ref().unwrap())?)?;
    let mut deferred = accepted.clone();
    let route = &mut deferred.technology.as_mut().unwrap().system.as_mut().unwrap().routes[0];
    route.interval_ms = 3000;
    deferred.plan_history = vec![portfolio::Revision {until_ms:5000, schedule:None}];
    let schedule = deferred.portfolio.as_mut().unwrap();
    schedule.kits.insert("map".into(), 2);
    schedule.orders[0].deadline_ms = 10000;
    deferred.horizon_ms = Some(10000);
    let release_times: Vec<_> = run(&deferred)?.events.into_iter().filter(|e| e.kind == "released").map(|e| e.at_ms).collect();
    assert_eq!(release_times, [5000, 8000]);
    assert_eq!(next.commitments().unwrap().orders.len(),2);
    assert_eq!(next.plan_history[0].until_ms,500);
    let report=run(&next)?;
    assert_eq!(report.summary.orders_on_time,vec![1,1]);
    assert_eq!(report.events.iter().filter(|e|e.kind=="operation_started").map(|e|e.at_ms).collect::<Vec<_>>(),[0,1000]);
    Ok(())
}

#[test]
fn removed_equipment_clears_only_dependent_route_data() -> Result<()> {
    use super::technology::Change;
    let mut graph = routed_cut(false)?.technology.unwrap();
    let system = graph.system.as_ref().unwrap();
    graph.system.as_mut().unwrap().exclusions = system
        .passages(&graph, &system.routes[0])?
        .into_iter()
        .map(|passage| passage.path)
        .collect();

    graph.apply(Change::Remove {
        id: "node-1".into(),
    })?;
    let system = graph.system.as_ref().unwrap();
    assert_eq!(system.routes[0].steps.len(), 2);
    assert_eq!(system.routes[0].links.len(), 2);
    assert!(system.exclusions.iter().all(|path| path.link != "raw"));
    assert!(!system.exclusions.is_empty());
    graph.apply(Change::Remove {
        id: "node-2".into(),
    })?;
    let system = graph.system.as_ref().unwrap();
    assert!(system.assignments.is_empty());
    assert!(system.exclusions.is_empty());
    assert!(system.operation("cut").is_some());
    assert!(system.routes[0].steps.iter().any(|step| step.id == "cut"));
    Ok(())
}

#[test]
fn equipment_paths_accept_unnamed_ports_and_preserve_old_assembly_endpoints() -> Result<()> {
    let mut model = serde_json::to_value(routed_cut(true)?)?;
    let graph = &mut model["technology"];
    let ports = graph["nodes"][4]["ports"].as_array_mut().unwrap();
    assert_eq!(ports.len(), 2);
    // Prior system diagrams used two assembly inputs and a third port for output.
    ports[1]["id"] = "port-3".into();
    let mut second = ports[0].clone();
    second["id"] = "port-2".into();
    ports.insert(1, second);
    for port in ports {
        port.as_object_mut().unwrap().remove("name");
    }
    for link in graph["links"].as_array_mut().unwrap() {
        if link["from"]["node"] == "node-5" {
            link["from"]["port"] = "port-3".into();
        }
        if link["from"]["node"] == "node-4" && link["to"]["node"] == "node-5" {
            link["to"]["port"] = "port-2".into();
        }
    }
    let scenario = Scenario::parse(&model.to_string())?;
    assert_eq!(run(&scenario)?.summary.good, 1);
    let graph = scenario.technology.unwrap();
    assert_eq!(graph.nodes[4].ports.len(), 3);
    assert!(
        graph
            .links
            .iter()
            .any(|link| link.to.node == "node-5" && link.to.port == "port-2")
    );
    Ok(())
}

#[test]
fn material_route_alternatives_and_exclusions_follow_equipment_topology() -> Result<()> {
    use super::technology::{CapacityMode, network::Capacity};
    let mut scenario = routed_cut(true)?;
    let graph = scenario.technology.as_mut().unwrap();
    graph.nodes[3].capacity_mode = CapacityMode::Slots;
    let system = graph.system.as_ref().unwrap();
    let paths = system.passages(graph, &system.routes[0])?;
    let system = graph.system.as_mut().unwrap();
    assert_eq!(
        paths.iter().filter(|path| path.path.link == "left").count(),
        2
    );
    system.exclusions = paths
        .into_iter()
        .filter(|path| path.path.equipment.iter().any(|id| id == "node-3"))
        .map(|path| path.path)
        .collect();
    system.capacities.push(Capacity {
        route: "map".into(),
        after: Some("cut".into()),
        slots: Some(1),
        share: None,
    });
    system.routes[0].releases = 3;
    let run = run(&scenario)?;
    assert_eq!(run.summary.good, 3);
    assert_eq!(run.summary.buffer_peaks["node-4"], 1);
    assert!(
        !run.events
            .iter()
            .any(|event| event.node.as_deref() == Some("node-3"))
    );
    Ok(())
}

#[test]
fn routed_cut_uses_one_draw_per_cycle_or_separate_draws_per_item() -> Result<()> {
    use super::technology::ScrapMode;
    let mut scenario = routed_cut(false)?;
    let system = scenario
        .technology
        .as_mut()
        .unwrap()
        .system
        .as_mut()
        .unwrap();
    system.routes[0].releases = 40;
    system.operations[0].recipe.scrap = 5000;
    system.operations[0].recipe.scrap_mode = ScrapMode::PerCycle;
    let finished_per_batch = |report: Report<'_>| {
        let mut counts = BTreeMap::<String, u64>::new();
        for event in report
            .events
            .iter()
            .filter(|event| event.kind == "finished")
        {
            *counts.entry(event.order.clone().unwrap()).or_default() += event.quantity.unwrap();
        }
        counts
    };
    let cycles = finished_per_batch(run(&scenario)?);
    assert!(!cycles.is_empty() && cycles.values().all(|&quantity| quantity == 2));
    scenario
        .technology
        .as_mut()
        .unwrap()
        .system
        .as_mut()
        .unwrap()
        .operations[0]
        .recipe
        .scrap_mode = ScrapMode::PerItem;
    assert!(
        finished_per_batch(run(&scenario)?)
            .values()
            .any(|&quantity| quantity == 1)
    );
    Ok(())
}

#[test]
fn missing_component_does_not_block_the_next_batch() -> Result<()> {
    use super::technology::ScrapMode;
    let mut scenario = routed_cut(true)?;
    let system = scenario
        .technology
        .as_mut()
        .unwrap()
        .system
        .as_mut()
        .unwrap();
    system.routes[0].releases = 40;
    system.operations[0].recipe.scrap = 2500;
    system.operations[0].recipe.scrap_mode = ScrapMode::PerItem;
    let report = run(&scenario)?;
    assert!(report.summary.good > 1);
    assert!(report.summary.scrap > 0);
    assert!(
        report
            .events
            .iter()
            .any(|event| event.kind == "route_shortage")
    );
    assert!(report.summary.remaining.is_empty());
    Ok(())
}

#[test]
fn percentage_norm_is_shared_by_buffers_and_unspecified_flow_has_zero_share() -> Result<()> {
    use super::technology::{CapacityMode, network::Capacity};
    let mut scenario = routed_cut(true)?;
    let graph = scenario.technology.as_mut().unwrap();
    for node in &mut graph.nodes[2..4] {
        node.capacity_mode = CapacityMode::Percent;
    }
    let system = graph.system.as_mut().unwrap();
    system.routes[0].releases = 4;
    system.capacities.push(Capacity {
        route: "map".into(),
        after: Some("cut".into()),
        slots: None,
        share: Some(6000),
    });
    let report = run(&scenario)?;
    assert_eq!(report.summary.good, 4);
    assert!(
        report
            .summary
            .accumulator_peaks
            .values()
            .all(|&peak| peak == 6000)
    );
    scenario
        .technology
        .as_mut()
        .unwrap()
        .system
        .as_mut()
        .unwrap()
        .capacities
        .clear();
    let report = run(&scenario)?;
    assert_eq!(report.summary.good, 4);
    assert!(
        report
            .summary
            .accumulator_peaks
            .values()
            .all(|&peak| peak == 0)
    );
    Ok(())
}

#[test]
fn routed_maintenance_pauses_work_and_clips_at_the_horizon() -> Result<()> {
    use technology::Maintenance;
    let mut scenario = routed_cut(false)?;
    let graph = scenario.technology.as_mut().unwrap();
    graph.nodes[1].maintenance = vec![
        Maintenance {
            duration_unit: String::new(),
            start_ms: 300,
            end_ms: 500,
        },
        Maintenance {
            duration_unit: String::new(),
            start_ms: 0,
            end_ms: 20,
        },
        Maintenance {
            duration_unit: String::new(),
            start_ms: 200,
            end_ms: 350,
        },
        Maintenance {
            duration_unit: String::new(),
            start_ms: 6000,
            end_ms: 9000,
        },
    ];
    let complete = run(&scenario)?;
    assert_eq!(complete.summary.end_ms, 1320);
    assert_eq!(complete.summary.nodes["node-2"].processing_ms, 1000);
    assert_eq!(complete.summary.nodes["node-2"].maintenance_ms, 320);
    assert_eq!(
        complete
            .events
            .iter()
            .find(|e| e.kind == "operation_started")
            .unwrap()
            .at_ms,
        20
    );
    scenario.horizon_ms = Some(310);
    let bounded = run(&scenario)?;
    let center = &bounded.summary.nodes["node-2"];
    assert_eq!(
        (
            bounded.summary.good,
            center.processing_ms,
            center.maintenance_ms,
            center.failures
        ),
        (0, 180, 130, 0)
    );
    Ok(())
}

#[test]
fn monte_carlo_uses_independent_reproducible_trials_and_the_good_output_target() -> Result<()> {
    let mut scenario = routed_cut(false)?;
    scenario.seed = 347;
    scenario.horizon_ms = Some(9200);
    scenario.target_good = Some(4);
    scenario.trials = 16;
    let graph = scenario.technology.as_mut().unwrap();
    graph.nodes[1].reliability = Some(technology::Reliability {
        mtbf_ms: 480,
        repair_ms: 170,
    });
    graph.nodes[1].maintenance = vec![technology::Maintenance {
        duration_unit: String::new(),
        start_ms: 200,
        end_ms: 1800,
    }];
    let system = graph.system.as_mut().unwrap();
    system.routes[0].releases = 20;
    system.operations[0].recipe.scrap = 4000;
    let restored = Scenario::parse(&serde_json::to_string(&scenario)?)?;
    let result = run(&restored)?;
    let stats = result.summary.monte_carlo.as_ref().unwrap();
    let mut single = scenario.clone();
    single.target_good = None;
    single.trials = 1;
    let mut goods = Vec::new();
    for i in 0..scenario.trials {
        single.seed = scenario.seed + u64::from(i);
        let trial = run(&single)?;
        let center = &trial.summary.nodes["node-2"];
        assert!(center.failures > 0);
        assert_eq!(
            center.processing_ms + center.repair_ms + center.maintenance_ms,
            9200
        );
        if i == 0 {
            assert_eq!(
                serde_json::to_vec(&trial.events)?,
                serde_json::to_vec(&result.events)?
            );
        }
        goods.push(trial.summary.good);
    }
    assert!(stats.good_min < stats.good_max && stats.scrap_mean > 0.0);
    assert_eq!(stats.good_mean, goods.iter().sum::<usize>() as f64 / 16.0);
    assert_eq!(
        stats.target_hits,
        Some(goods.iter().filter(|v| **v >= 4).count() as u32)
    );
    assert_eq!(stats.end_p90_ms, 9200);
    let files = result.files()?;
    let repeated = run(&restored)?.files()?;
    assert_eq!(files.passport, repeated.passport);
    assert_eq!(files.summary, repeated.summary);
    assert_eq!(files.events, repeated.events);
    Ok(())
}

#[test]
fn monte_carlo_reports_progress_in_order_and_stops_when_cancelled() -> Result<()> {
    let mut scenario = routed_cut(false)?;
    scenario.trials = 16;

    let mut completed = Vec::new();
    let error = engine::run_series(&scenario, |count| {
        completed.push(count);
        ensure!(count < 4, "cancelled at trial 4");
        Ok(())
    })
    .err()
    .expect("the progress callback should cancel the series");
    assert_eq!(error.to_string(), "cancelled at trial 4");
    assert_eq!(completed, [0, 1, 2, 3, 4]);

    completed.clear();
    engine::run_series(&scenario, |count| {
        completed.push(count);
        Ok(())
    })?;
    assert_eq!(completed, (0..=scenario.trials).collect::<Vec<_>>());
    Ok(())
}

#[test]
fn invalid_reliability_windows_and_trial_counts_are_rejected() -> Result<()> {
    let mut scenario = routed_cut(false)?;
    scenario.trials = 0;
    assert!(run(&scenario).is_err());
    scenario.trials = MAX_TRIALS + 1;
    assert!(scenario.validate().is_err());
    scenario.trials = 1;
    let graph = scenario.technology.as_mut().unwrap();
    graph.nodes[0].reliability = Some(technology::Reliability {
        mtbf_ms: 1,
        repair_ms: 1,
    });
    assert!(graph.validate().is_err());
    graph.nodes[0].reliability = None;
    graph.nodes[1].maintenance = vec![technology::Maintenance {
        duration_unit: String::new(),
        start_ms: 100,
        end_ms: 99,
    }];
    assert!(graph.validate().is_err());
    graph.nodes[1].maintenance.clear();
    graph.nodes[1].reliability = Some(technology::Reliability {
        mtbf_ms: 0,
        repair_ms: 10,
    });
    assert!(graph.validate().is_err());
    Ok(())
}

#[test]
fn a_failure_at_completion_is_repaired_while_the_center_is_idle() -> Result<()> {
    let mut scenario = routed_cut(false)?;
    let graph = scenario.technology.as_mut().unwrap();
    graph.nodes[1].reliability = Some(technology::Reliability {
        mtbf_ms: 1,
        repair_ms: 10,
    });
    let system = graph.system.as_mut().unwrap();
    system.operations[0].recipe.duration_ms = 1;
    system.routes[0].releases = 2;
    system.routes[0].interval_ms = 100;
    let result = run(&scenario)?;
    let center = &result.summary.nodes["node-2"];
    assert_eq!(
        (result.summary.end_ms, center.repair_ms, center.failures),
        (101, 10, 2)
    );
    let failures: Vec<_> = result
        .events
        .iter()
        .filter(|e| e.kind == "machine_failed")
        .map(|e| e.at_ms)
        .collect();
    assert_eq!(failures, [1, 101]);
    assert!(
        result
            .events
            .iter()
            .any(|e| e.kind == "repair_finished" && e.at_ms == 11)
    );
    assert!(
        result
            .events
            .windows(2)
            .all(|e| e[0].id + 1 == e[1].id && e[0].at_ms <= e[1].at_ms)
    );
    Ok(())
}

fn planned_cut(mode: OutputMode, target: u32) -> Result<Scenario> {
    let mut scenario = routed_cut(false)?;
    let system = scenario
        .technology
        .as_mut()
        .unwrap()
        .system
        .as_mut()
        .unwrap();
    system.routes[0].links.retain(|l| l.id != "right");
    scenario.target_good = Some(target);
    scenario.horizon_ms = Some(70_000);
    scenario.output_plan = Some(OutputPlan {
        execution: None,
        reserve: None,
        route: "map".into(),
        mode,
    });
    Ok(scenario)
}

#[test]
fn fixed_attempts_and_replacements_share_the_first_ten_quality_draws() -> Result<()> {
    let mut scenario = planned_cut(OutputMode::Fixed, 10)?;
    scenario
        .technology
        .as_mut()
        .unwrap()
        .system
        .as_mut()
        .unwrap()
        .operations[0]
        .recipe
        .scrap = 1000;
    // Pick a reproducible stream with exactly one reject in the first ten and a good replacement.
    for seed in 0..64 {
        scenario.seed = seed;
        scenario.output_plan.as_mut().unwrap().mode = OutputMode::Fixed;
        let fixed = run(&scenario)?;
        if fixed.summary.good != 9 {
            continue;
        }
        let output = fixed.summary.planned_output.unwrap();
        assert_eq!(
            (output.started_units, output.good, output.lost_units),
            (10, 9, 1)
        );
        assert_eq!(fixed.summary.monte_carlo.unwrap().target_hits, Some(0));
        scenario.output_plan.as_mut().unwrap().mode = OutputMode::Good;
        let replenished = run(&scenario)?;
        let output = replenished.summary.planned_output.unwrap();
        assert_eq!(output.good, 10);
        if output.lost_units != 1 {
            continue;
        }
        assert_eq!(output.started_units, 11);
        assert_eq!(replenished.summary.end_ms, 11_000);
        assert_eq!(
            replenished
                .events
                .iter()
                .filter(|e| e.kind == "released")
                .count(),
            11
        );
        assert_eq!(
            replenished.summary.monte_carlo.unwrap().target_hits,
            Some(1)
        );
        return Ok(());
    }
    anyhow::bail!("missing one-reject case")
}

#[test]
fn impossible_good_target_stops_at_horizon_and_respects_release_spacing() -> Result<()> {
    let mut s = planned_cut(OutputMode::Good, 1)?;
    let system = s.technology.as_mut().unwrap().system.as_mut().unwrap();
    system.operations[0].recipe.scrap = 10_000;
    system.routes[0].interval_ms = 1500;
    s.trials = 3;
    s.horizon_ms = Some(4000);
    let result = run(&s)?;
    let output = result.summary.planned_output.unwrap();
    assert_eq!(
        (output.good, output.lost_units, output.started_units),
        (0, 3, 3)
    );
    assert_eq!(result.summary.end_ms, 4000);
    assert_eq!(result.summary.monte_carlo.unwrap().target_hits, Some(0));
    let times: Vec<_> = result
        .events
        .iter()
        .filter(|e| e.kind == "released")
        .map(|e| e.at_ms)
        .collect();
    assert_eq!(times, [0, 1500, 3000]);
    s.horizon_ms = None;
    assert!(run(&s).is_err());
    Ok(())
}

#[test]
fn assembly_shortage_counts_final_units_and_other_routes_keep_their_schedule() -> Result<()> {
    let mut s = routed_cut(true)?;
    let sys = s.technology.as_mut().unwrap().system.as_mut().unwrap();
    let mut background = sys.routes[0].clone();
    background.id = "background".into();
    background.releases = 2;
    sys.routes.push(background);
    sys.operations[0].recipe.scrap = 10_000;
    s.output_plan = Some(OutputPlan {
        execution: None,
        reserve: None,
        route: "map".into(),
        mode: OutputMode::Good,
    });
    s.target_good = Some(1);
    s.horizon_ms = Some(5500);
    let result = run(&s)?;
    let issued = |map| {
        result
            .events
            .iter()
            .filter(|e| e.stage.as_deref() == Some(map) && e.kind == "released")
            .count()
    };
    assert_eq!(issued("background"), 2);
    let losses = result
        .events
        .iter()
        .filter(|e| e.kind == "route_shortage" && e.stage.as_deref() == Some("map"))
        .count();
    let o = result.summary.planned_output.unwrap();
    assert_eq!(o.lost_units, losses as u64);
    assert_eq!(o.started_units, issued("map") as u64);
    assert_eq!(o.started_units, o.lost_units + 1);
    assert_eq!(o.good, 0);
    Ok(())
}

#[test]
fn planned_output_counts_only_its_route_and_preserves_whole_cycles() -> Result<()> {
    let mut s = routed_cut(false)?;
    s.target_good = Some(3);
    s.output_plan = Some(OutputPlan {
        execution: None,
        reserve: None,
        route: "map".into(),
        mode: OutputMode::Fixed,
    });
    assert_eq!(run(&s)?.summary.good, 4); // Whole two-unit cycles.
    let sys = s.technology.as_mut().unwrap().system.as_mut().unwrap();
    let mut other = sys.routes[0].clone();
    other.id = "other".into();
    sys.routes.push(other);
    s.output_plan.as_mut().unwrap().mode = OutputMode::Good;
    s.horizon_ms = Some(70_000);
    let r = run(&s)?;
    assert_eq!(r.summary.good, 6);
    let o = r.summary.planned_output.unwrap();
    assert_eq!((o.started_units, o.good, o.lost_units), (4, 4, 0));
    assert_eq!(r.summary.monte_carlo.unwrap().good_mean, 4.0);
    s.horizon_ms = Some(1000);
    assert_eq!(run(&s)?.summary.monte_carlo.unwrap().target_hits, Some(0));
    Ok(())
}

#[test]
fn consumer_orders_share_periodic_source_stock_across_routes() -> Result<()> {
    use technology::{ConsumerOrder, Supply};
    let mut s = planned_cut(OutputMode::Fixed, 10)?;
    s.output_plan = None;
    s.target_good = None;
    let g = s.technology.as_mut().unwrap();
    let routes = &mut g.system.as_mut().unwrap().routes;
    let mut second = routes[0].clone();
    second.id = "second".into();
    routes.push(second);
    g.nodes[4].orders.insert(
        "map".into(),
        ConsumerOrder {
            count: 2,
            interval_ms: 3000,
        },
    );
    g.nodes[4].orders.insert(
        "second".into(),
        ConsumerOrder {
            count: 2,
            interval_ms: 1000,
        },
    );
    g.nodes[0].supply = Some(Supply {
        quantity: 2,
        period_ms: 5000,
        delay_probability: 0,
        mean_delay_ms: 0,
    });
    let result = run(&s)?;
    let releases: Vec<_> = result
        .events
        .iter()
        .filter(|e| e.kind == "released")
        .map(|e| (e.order.as_deref().unwrap(), e.at_ms))
        .collect();
    assert_eq!(
        releases,
        [
            ("map-1", 0),
            ("second-1", 0),
            ("second-2", 5000),
            ("map-2", 5000)
        ]
    );
    assert_eq!((result.summary.good, result.summary.end_ms), (4, 7000));
    let supply = &result.summary.supplies["node-1"];
    assert_eq!(
        (
            supply.received,
            supply.stock,
            supply.deliveries,
            supply.delayed
        ),
        (4, 0, 2, 0)
    );
    s.horizon_ms = Some(4000);
    let truncated = run(&s)?;
    assert_eq!(
        (truncated.summary.good, truncated.summary.remaining.len()),
        (2, 2)
    );
    Ok(())
}

#[test]
fn supply_delays_shift_arrivals_without_scrapping_or_moving_the_next_due_date() -> Result<()> {
    use technology::{ConsumerOrder, Supply};
    let mut s = planned_cut(OutputMode::Good, 2)?;
    s.trials = 3;
    let graph = s.technology.as_mut().unwrap();
    graph.nodes[0].supply = Some(Supply {
        quantity: 1,
        period_ms: 2000,
        delay_probability: 10_000,
        mean_delay_ms: 1,
    });
    graph.nodes[4].orders.insert(
        "map".into(),
        ConsumerOrder {
            count: 0,
            interval_ms: 0,
        },
    );
    let result = run(&s)?;
    let times = |kind| {
        result
            .events
            .iter()
            .filter(|e| e.kind == kind)
            .map(|e| e.at_ms)
            .collect::<Vec<_>>()
    };
    assert_eq!(times("supply_delayed"), [0, 2000]);
    assert_eq!(times("supply_arrived"), [1, 2001]);
    assert_eq!(times("finished"), [1001, 3001]);
    assert_eq!(result.summary.monte_carlo.unwrap().target_hits, Some(3));
    assert_eq!(result.summary.scrap, 0);
    s.output_plan = None;
    assert_eq!(run(&s)?.summary.good, 0);
    Ok(())
}

#[test]
fn an_input_may_span_multiple_supply_lots() -> Result<()> {
    use technology::Supply;
    let mut s = planned_cut(OutputMode::Good, 1)?;
    let graph = s.technology.as_mut().unwrap();
    graph.nodes[0].supply = Some(Supply {
        quantity: 2,
        period_ms: 500,
        delay_probability: 0,
        mean_delay_ms: 1,
    });
    graph.system.as_mut().unwrap().routes[0].links[0].quantity = 5;
    s.horizon_ms = Some(999);
    let r = run(&s)?;
    assert_eq!((r.summary.released, r.summary.good), (4, 0));
    s.horizon_ms = Some(2000);
    let r = run(&s)?;
    assert_eq!((r.summary.released, r.summary.good), (5, 1));
    assert_eq!(r.summary.supplies["node-1"].stock, 5);
    Ok(())
}

#[test]
fn upfront_reserve_scales_only_the_rounded_excess() -> Result<()> {
    let mut s = planned_cut(OutputMode::Fixed, 100)?;
    s.horizon_ms = None;
    s.technology
        .as_mut()
        .unwrap()
        .system
        .as_mut()
        .unwrap()
        .operations[0]
        .recipe
        .scrap = 200;
    for (basis, percent, batch) in [
        (ReserveBasis::Loss, 100, 103),
        (ReserveBasis::Loss, 115, 104),
        (ReserveBasis::Plan, 15, 115),
        (ReserveBasis::Loss, 0, 100),
    ] {
        s.output_plan.as_mut().unwrap().reserve = Some(Reserve { basis, percent });
        let r = run(&s)?;
        let o = r.summary.planned_output.unwrap();
        assert_eq!((o.batch_target, o.started_units), (Some(batch), batch));
        assert_eq!(
            r.summary.monte_carlo.unwrap().target_hits,
            Some(u32::from(o.good >= 100))
        );
    }
    Ok(())
}

#[test]
fn reserve_counts_shared_machining_cycle_and_final_assembly() -> Result<()> {
    use technology::ScrapMode;
    let mut s = routed_cut(true)?;
    s.target_good = Some(100);
    s.output_plan = Some(OutputPlan {
        execution: None,
        route: "map".into(),
        mode: OutputMode::Fixed,
        reserve: Some(Reserve {
            basis: ReserveBasis::Loss,
            percent: 100,
        }),
    });
    for (mode, expected) in [(ScrapMode::PerCycle, 114), (ScrapMode::PerItem, 116)] {
        let sys = s.technology.as_mut().unwrap().system.as_mut().unwrap();
        sys.operations[0].recipe.scrap = 200;
        sys.operations[0].recipe.scrap_mode = mode;
        sys.operations[1].recipe.scrap = 1000;
        assert_eq!(
            run(&s)?.summary.planned_output.unwrap().batch_target,
            Some(expected)
        );
    }
    Ok(())
}

#[test]
fn portfolio_exact_reserve_and_schedule_match_two_deadlines() -> Result<()> {
    let project: crate::project::Project = serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/fast-and-precise-machines.json")))?;
    let model = project.production_model.unwrap();
    for (horizon, extra, fast, precise, p) in [
        (3000, 4, 8, 16, 83.00273404736156),
        (100000, 1, 0, 21, 93.46511604571319),
    ] {
        let cfg = optimization::Config {
            objective: optimization::Objective::Portfolio,
            target: 20,
            horizon_ms: horizon,
            reliability_pct: 80.,
            validation: 60,
            ..model.optimization_preset.clone().unwrap()
        };
        let report = optimization::run(&model, cfg, |_, _| Ok(()))?;
        let info = report.portfolio.unwrap();
        assert_eq!((info.lower_kits, info.upper_kits), (extra, extra));
        assert_eq!(
            info.materials["raw-blank"],
            (20 + u64::from(extra), u64::from(extra))
        );
        assert!((info.exact_pct.unwrap() - p).abs() < 1e-9);
        for (m, n) in [("node-2", fast), ("node-4", precise)] {
            assert_eq!((info.machines[m].min, info.machines[m].max), (n, n));
        }
        let saved = Scenario::parse(&serde_json::to_string(&report.replay)?)?;
        assert_eq!(
            run(&saved)?.summary.monte_carlo.unwrap().target_hits,
            Some(report.validation.hits)
        );
    }
    Ok(())
}

#[test]
fn portfolio_assembly_shared_resource_credit_deadlines_and_joint_replay() -> Result<()> {
    let mut model = routed_cut(true)?;
    let sys = model.technology.as_mut().unwrap().system.as_mut().unwrap();
    let mut second = sys.routes[0].clone();
    second.id = "urgent".into();
    sys.routes.push(second);
    let order = |route: &str, deadline_ms| portfolio::Order {
        route: route.into(),
        sink: "node-6".into(),
        product: "part".into(),
        quantity: 1,
        deadline_work: None,
        deadline_ms,
    };
    let cfg = optimization::Config {
        objective: optimization::Objective::Portfolio,
        orders: vec![
            order("map", 4000),
            order("urgent", 2000),
            order("map", 5000),
        ],
        training: 3,
        validation: 30,
        reliability_pct: 80.,
        ..Default::default()
    };
    let report = optimization::run(&model, cfg, |_, _| Ok(()))?;
    let a = report.portfolio.unwrap();
    assert!(a.exact_pct.is_none());
    assert_eq!((a.lower_kits, a.upper_kits), (0, 0));
    assert_eq!(a.materials["blank"], (3, 0));
    let log = run(&report.replay)?;
    assert_eq!(log.summary.orders_on_time, vec![1, 1, 1]);
    assert_eq!(log.summary.monte_carlo.unwrap().target_hits, Some(30));
    let first = log
        .events
        .iter()
        .find(|e| e.kind == "operation_started")
        .unwrap();
    assert_eq!(first.stage.as_deref(), Some("urgent"));
    let plan = report.replay.portfolio.unwrap();
    let mut counts = vec![0; 3];
    plan.credit(&mut counts, "map", "node-6", "part", 4000, 1);
    plan.credit(&mut counts, "map", "node-6", "part", 5001, 1);
    assert_eq!(counts, vec![1, 0, 0]);
    assert!(!plan.success(&counts));
    Ok(())
}

#[test]
fn portfolio_keeps_an_accepted_job_and_reroutes_waiting_work_on_failure() -> Result<()> {
    let project: crate::project::Project = serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/fast-and-precise-machines.json")))?;
    let mut model = project.production_model.unwrap();
    let g = model.technology.as_mut().unwrap();
    let machine = &mut g.nodes.iter_mut().find(|n| n.id == "node-4").unwrap();
    machine.reliability = Some(technology::Reliability {
        mtbf_ms: 1,
        repair_ms: 3000,
    });
    let route = &mut g.system.as_mut().unwrap().routes[0];
    route.interval_ms = 10;
    model.output_plan = None;
    model.horizon_ms = Some(1000);
    model.trials = 1;
    model.target_good = None;
    model.portfolio = Some(portfolio::Schedule {
        orders: vec![portfolio::Order {
            route: "map".into(),
            product: "machined-base".into(),
            sink: "node-3".into(),
            quantity: 2,
            deadline_work: None,
            deadline_ms: 1000,
        }],
        kits: BTreeMap::from([("map".into(), 3)]),
        policy: portfolio::Policy {
            dispatch: Dispatch::Quality,
            urgency: true,
            group_setups:false,
            shares: BTreeMap::new(),
            quotas: BTreeMap::new(),
        },
    });
    let log = run(&model)?;
    let starts: Vec<_> = log
        .events
        .iter()
        .filter(|e| e.kind == "operation_started")
        .map(|e| (e.at_ms, e.node.as_deref()))
        .collect();
    assert_eq!(
        starts,
        vec![
            (0, Some("node-4")),
            (10, Some("node-2")),
            (110, Some("node-2"))
        ]
    );
    Ok(())
}

#[test]
fn portfolio_two_individually_feasible_orders_exceed_shared_capacity() -> Result<()> {
    let mut model = planned_cut(OutputMode::Fixed, 1)?;
    let sys = model.technology.as_mut().unwrap().system.as_mut().unwrap();
    let mut other = sys.routes[0].clone();
    other.id = "other".into();
    sys.routes.push(other);
    let orders = ["map", "other"]
        .into_iter()
        .map(|route| portfolio::Order {
            route: route.into(),
            sink: "node-5".into(),
            product: "left".into(),
            quantity: 1,
            deadline_work: None,
            deadline_ms: 1000,
        })
        .collect();
    let cfg = optimization::Config {
        objective: optimization::Objective::Portfolio,
        orders,
        ..Default::default()
    };
    let err = optimization::run(&model, cfg, |_, _| Ok(()))
        .err()
        .unwrap()
        .to_string();
    assert!(err.contains("2000") && err.contains("Невыполнимо"), "{err}");
    Ok(())
}

#[test]
fn portfolio_kits_preserve_simultaneous_release_slots() -> Result<()> {
    use technology::{ConsumerOrder, network::Target};
    let mut model = routed_cut(false)?;
    let graph = model.technology.as_mut().unwrap();
    let mut route = graph.system.as_ref().unwrap().routes[0].clone();
    let mut second = route.steps.last().unwrap().clone();
    second.target = Target::Sink("node-6".into());
    route.steps.push(second);
    for (i, interval_ms) in [(4, 70), (5, 100)] {
        graph.nodes[i].orders.insert(
            route.id.clone(),
            ConsumerOrder {
                count: 2,
                interval_ms,
            },
        );
    }
    assert_eq!(
        portfolio::release_times(&route, graph)
            .take(6)
            .collect::<Vec<_>>(),
        [0, 0, 70, 100, 170, 240]
    );
    Ok(())
}

fn two_cutting_machines() -> Result<Scenario> {
    use technology::{Change, Endpoint, Link};
    let mut model = planned_cut(OutputMode::Fixed, 1)?;
    let graph = model.technology.as_mut().unwrap();
    graph.apply(Change::Paste {
        node: graph.nodes[1].clone(),
        operations: vec!["cut".into()],
    })?;
    for (a, from, b) in [(1, 1, 7), (7, 2, 3)] {
        graph.apply(Change::Connect {
            link: Link {
                from: Endpoint {
                    node: format!("node-{a}"),
                    port: format!("port-{from}"),
                },
                to: Endpoint {
                    node: format!("node-{b}"),
                    port: "port-1".into(),
                },
            },
        })?;
    }
    Ok(model)
}

#[test]
fn dispatch_uses_machine_specific_time_quality_and_known_maintenance() -> Result<()> {
    let mut s = two_cutting_machines()?;
    let recipe = technology::MachineOperation {
        duration_ms: Some(100),
        scrap: Some(10_000),
    };
    s.technology.as_mut().unwrap().nodes[6]
        .operation_settings
        .insert("cut".into(), recipe);
    let mut run_with = |dispatch| -> Result<(usize, u64)> {
        s.output_plan.as_mut().unwrap().execution = Some(Execution {
            dispatch,
            max_cycles: 1,
        });
        let r = run(&s)?;
        Ok((r.summary.good, r.summary.end_ms))
    };
    assert_eq!(run_with(Dispatch::Finish)?, (0, 100));
    assert_eq!(run_with(Dispatch::Yield)?, (1, 1000));
    let node = &mut s.technology.as_mut().unwrap().nodes[6];
    node.operation_settings.get_mut("cut").unwrap().scrap = None;
    node.maintenance.push(technology::Maintenance {
        duration_unit: String::new(),
        start_ms: 50,
        end_ms: 2000,
    });
    s.output_plan
        .as_mut()
        .unwrap()
        .execution
        .as_mut()
        .unwrap()
        .dispatch = Dispatch::Finish;
    assert_eq!(run(&s)?.summary.end_ms, 1000);
    s.technology.as_mut().unwrap().nodes[6].maintenance.clear();
    s.output_plan
        .as_mut()
        .unwrap()
        .execution
        .as_mut()
        .unwrap()
        .max_cycles = 12;
    let report = run(&s)?;
    assert_eq!(report.summary.good, 12);
    assert!(report.summary.nodes["node-7"].starts > report.summary.nodes["node-2"].starts);
    assert!(report.summary.nodes["node-2"].starts >= 1);
    let system = s.technology.as_mut().unwrap().system.as_mut().unwrap();
    let mut other = system.routes[0].clone();
    other.id = "background".into();
    system.routes.insert(0, other);
    let report = run(&s)?;
    let background = report
        .events
        .iter()
        .find(|e| e.stage.as_deref() == Some("background") && e.kind == "operation_started")
        .unwrap();
    assert_eq!(background.node.as_deref(), Some("node-2"));
    Ok(())
}

#[test]
fn optimization_compares_parallel_reserve_with_replacements_and_replays_holdout() -> Result<()> {
    use super::optimization::{self, Config, Objective};
    let mut s = two_cutting_machines()?;
    let system = s.technology.as_mut().unwrap().system.as_mut().unwrap();
    system.operations[0].recipe.scrap = 5000;
    system.routes[0].links[0].quantity = 3;
    let cfg = Config {
        route: "map".into(),
        target: 1,
        horizon_ms: 1000,
        max_cycles: 2,
        training: 80,
        validation: 30,
        reliability_pct: 20.,
        ..Default::default()
    };
    let material = optimization::run(&s, cfg.clone(), |_, _| Ok(()))?;
    assert_eq!(material.tested.len(), 9);
    assert_eq!(material.validation.mean_blanks, 3.);
    let best = optimization::run(
        &s,
        Config {
            objective: Objective::Reliability,
            ..cfg.clone()
        },
        |_, _| Ok(()),
    )?;
    assert_eq!(best.winner.mode, OutputMode::Fixed);
    assert_eq!(best.winner.cycles, 2);
    assert!(best.tested[0].stats.hits > material.tested[0].stats.hits);
    assert_eq!(best.validation.mean_blanks, 6.);
    assert_eq!(
        best.validation.blanks_by_product["blank"],
        6 * u64::from(cfg.validation)
    );
    assert_ne!(best.validation_seed, best.training_seed);
    let replay = Scenario::parse(&serde_json::to_string(&best.replay)?)?;
    let ordinary = run(&replay)?.summary.monte_carlo.unwrap();
    assert_eq!(ordinary.target_hits, Some(best.validation.hits));
    assert_eq!(ordinary.good_mean, best.validation.mean_good);
    let mut capped = best.replay.clone();
    capped.horizon_ms = Some(5000);
    capped.trials = 1;
    capped.output_plan.as_mut().unwrap().mode = OutputMode::Good;
    capped
        .technology
        .as_mut()
        .unwrap()
        .system
        .as_mut()
        .unwrap()
        .operations[0]
        .recipe
        .scrap = 10_000;
    let output = run(&capped)?.summary.planned_output.unwrap();
    assert_eq!((output.started_units, output.good), (2, 0));
    assert!(
        optimization::run(&s, cfg, |n, _| {
            anyhow::ensure!(n < 3, "cancelled");
            Ok(())
        })
        .is_err()
    );
    Ok(())
}

#[test]
fn optimization_reports_match_with_serial_and_parallel_trials() -> Result<()> {
    use optimization::{Config, Objective, run_with_workers};

    let mut model = Scenario::parse(include_str!(concat!(
        env!("OUT_DIR"),
        "/fast-and-precise-machines.planning.json"
    )))?;
    model.seed = u64::MAX - 5;
    let preset = model.optimization_preset.clone().unwrap();
    for objective in [
        Objective::Material,
        Objective::Reliability,
        Objective::MinimumReserve,
        Objective::Portfolio,
    ] {
        let mut cfg = Config {
            objective,
            training: 19,
            validation: 57,
            ..preset.clone()
        };
        if matches!(objective, Objective::MinimumReserve | Objective::Portfolio) {
            cfg.target = 20;
            cfg.horizon_ms = 100_000;
            cfg.reliability_pct = 70.;
        }
        let measure = |workers| -> Result<_> {
            let mut progress = Vec::new();
            let report = run_with_workers(&model, cfg.clone(), |done, total| {
                if progress.last() != Some(&(done, total)) {
                    progress.push((done, total));
                }
                Ok(())
            }, workers)?;
            Ok((serde_json::to_vec(&report)?, progress))
        };
        let (serial, serial_progress) = measure(1)?;
        let (parallel, parallel_progress) = measure(4)?;
        assert!(serial == parallel, "different report for {objective:?}");
        assert_eq!(serial_progress, parallel_progress, "{objective:?}");
    }
    Ok(())
}

#[test]
fn quick_search_refines_without_duplicates_and_reports_unconfirmed_threshold() -> Result<()> {
    let s = planned_cut(OutputMode::Fixed, 1)?;
    let cfg = optimization::Config {
        route: "map".into(),
        target: 1,
        max_cycles: 24,
        training: 1,
        validation: 1,
        horizon_ms: 1,
        ..Default::default()
    };
    let mut progress = 0;
    let res = optimization::run(&s, cfg, |n, limit| {
        assert!(n >= progress && n <= limit);
        progress = n;
        Ok(())
    })?;
    assert!(!res.confirmed);
    assert_eq!(res.validation.hits, 0);
    assert_eq!(
        res.tested
            .iter()
            .filter(|e| e.candidate.mode == OutputMode::Good)
            .count(),
        3
    );
    for rule in [Dispatch::Queue, Dispatch::Finish, Dispatch::Yield] {
        let sizes: Vec<_> = res
            .tested
            .iter()
            .filter(|e| e.candidate.dispatch == rule && e.candidate.mode == OutputMode::Fixed)
            .map(|e| e.candidate.cycles)
            .collect();
        assert!(sizes.contains(&1) && sizes.contains(&2) && sizes.contains(&24));
        assert_eq!(
            sizes.len(),
            sizes
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
        );
    }
    Ok(())
}

#[test]
fn assigned_operation_overrides_inherit_independently_and_follow_equipment_edits() -> Result<()> {
    use technology::{
        Change, MachineOperation,
        network::{Assignment, Edit as NetworkEdit},
    };
    let mut s = planned_cut(OutputMode::Fixed, 10)?;
    let graph = s.technology.as_mut().unwrap();
    graph.system.as_mut().unwrap().operations[0].recipe.scrap = 10_000;
    graph.nodes[1].operation_settings.insert(
        "cut".into(),
        MachineOperation {
            duration_ms: None,
            scrap: Some(0),
        },
    );
    s.output_plan.as_mut().unwrap().reserve = Some(Reserve {
        basis: ReserveBasis::Loss,
        percent: 100,
    });
    let r = run(&s)?;
    assert_eq!((r.summary.good, r.summary.end_ms), (10, 10_000));
    let graph = s.technology.as_mut().unwrap();
    graph.apply(Change::Paste {
        node: graph.nodes[1].clone(),
        operations: vec!["cut".into()],
    })?;
    assert_eq!(graph.nodes[6].operation_settings["cut"].scrap, Some(0));
    graph.apply(Change::Network {
        edit: NetworkEdit::Assign {
            assignment: Assignment {
                equipment: "node-7".into(),
                operation: "cut".into(),
            },
            enabled: false,
        },
    })?;
    assert!(graph.nodes[6].operation_settings.is_empty());
    graph.nodes[1]
        .operation_settings
        .get_mut("cut")
        .unwrap()
        .duration_ms = Some(0);
    assert!(graph.validate().is_err());
    Ok(())
}

#[test]
fn minimum_reserve_finds_and_replays_the_smallest_confirmed_batch() -> Result<()> {
    use optimization::{Config, Objective};
    let project: crate::project::Project = serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/fast-and-precise-machines.json")))?;
    let model = project.production_model.unwrap();
    let cfg = Config {
        objective: Objective::MinimumReserve,
        target: 20,
        horizon_ms: 100_000,
        max_cycles: 1,
        ..model.optimization_preset.clone().unwrap()
    };
    let report = optimization::run(&model, cfg, |_, _| Ok(()))?;
    let plan = report.reserve_plan.as_ref().unwrap();
    assert_eq!(
        (
            plan.nominal_cycles,
            plan.required_blanks,
            plan.reserve_blanks
        ),
        (20, 21, 1)
    );
    assert!(report.confirmed);
    assert_eq!(report.winner.dispatch, Dispatch::Quality);
    assert_eq!(report.winner.mode, OutputMode::Fixed);
    assert!(report.tested.iter().any(|e| e.candidate.cycles == 20));
    assert_eq!(report.validation.machines["node-4"].starts, 21 * 500);
    assert_eq!(report.validation.machines["node-2"].starts, 0);
    let series = run(&report.replay)?.summary.monte_carlo.unwrap();
    assert_eq!(series.target_hits, Some(report.validation.hits));
    Ok(())
}

#[test]
fn minimum_reserve_counts_components_and_accepts_a_zero_reserve() -> Result<()> {
    let mut s = planned_cut(OutputMode::Fixed, 5)?;
    let sys = s.technology.as_mut().unwrap().system.as_mut().unwrap();
    sys.routes[0].links[0].quantity = 3;
    sys.routes[0].links[1].quantity = 2;
    let cfg = optimization::Config {
        route: "map".into(),
        objective: optimization::Objective::MinimumReserve,
        target: 5,
        horizon_ms: 5000,
        max_cycles: 0,
        training: 5,
        validation: 40,
        reliability_pct: 80.,
        ..Default::default()
    };
    let r = optimization::run(&s, cfg.clone(), |_, _| Ok(()))?;
    let plan = r.reserve_plan.unwrap();
    assert_eq!(
        (
            plan.nominal_cycles,
            plan.required_blanks,
            plan.reserve_blanks
        ),
        (3, 9, 0)
    );
    assert_eq!(plan.by_product["blank"].required, 9);
    assert_eq!(r.validation.mean_blanks, 9.);
    let too_short = optimization::Config {
        horizon_ms: 999,
        ..cfg.clone()
    };
    assert!(
        optimization::run(&s, too_short, |_, _| Ok(()))
            .err()
            .unwrap()
            .to_string()
            .contains("не более 0")
    );
    let too_few = optimization::Config {
        validation: 1,
        ..cfg.clone()
    };
    assert!(
        optimization::run(&s, too_few, |_, _| Ok(()))
            .err()
            .unwrap()
            .to_string()
            .contains("испытаний")
    );
    s.technology
        .as_mut()
        .unwrap()
        .system
        .as_mut()
        .unwrap()
        .operations[0]
        .recipe
        .scrap = 10_000;
    assert!(
        optimization::run(&s, cfg, |_, _| Ok(()))
            .err()
            .unwrap()
            .to_string()
            .contains("не более 0")
    );
    Ok(())
}

#[test]
fn reserve_search_stops_when_extra_parallel_jobs_can_only_finish_after_the_deadline() -> Result<()>
{
    let project: crate::project::Project = serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/fast-and-precise-machines.json")))?;
    let mut model = project.production_model.unwrap();
    for n in &mut model.technology.as_mut().unwrap().nodes {
        if let Some(op) = n.operation_settings.get_mut("cut") {
            op.scrap = Some(9500);
        }
    }
    let config = optimization::Config {
        target: 1,
        horizon_ms: 100,
        reliability_pct: 80.,
        objective: optimization::Objective::MinimumReserve,
        training: 15,
        validation: 50,
        ..model.optimization_preset.clone().unwrap()
    };
    let result = optimization::run(&model, config, |done, _| {
        anyhow::ensure!(done <= 4 * 4 * 15, "unexpectedly continued searching");
        Ok(())
    });
    assert!(
        result
            .err()
            .unwrap()
            .to_string()
            .contains("от 1 до 4 циклов")
    );
    Ok(())
}

#[test]
fn stand_start_binds_only_selected_ids_even_with_identical_names() -> Result<()> {
    use technology::Kind;

    let mut project = crate::project::Project::from_factory(include_bytes!(
        "../../examples/production-cell.factory"
    ))?;
    assert_eq!(project.parts.len(), 27);
    for part in &mut project.parts {
        if matches!(part.id.as_str(), "good_exit" | "reject_exit") {
            part.name = "Выход".into();
        }
    }
    let original = serde_json::to_value(&project)?;
    let mut editor = Editor::parse(&Editor::empty_technology("Test"))?;
    editor.apply_with_project(
        Edit::AddFromStand {
            equipment: vec!["reject_exit".into(), "source".into(), "cnc".into()],
        },
        Some(&project),
    )?;
    let graph = editor.scenario.technology.as_ref().unwrap();
    assert_eq!(
        graph
            .nodes
            .iter()
            .map(|n| (n.stand_id(), n.kind))
            .collect::<Vec<_>>(),
        [
            (Some("source"), Kind::Source),
            (Some("cnc"), Kind::Machine),
            (Some("reject_exit"), Kind::Sink),
        ]
    );
    assert_eq!(graph.nodes[2].name, "Выход");
    assert!(graph.links.is_empty());
    assert!(
        graph
            .nodes
            .iter()
            .all(|n| n.recipes.is_empty() && n.materials.is_empty())
    );
    let system = graph.system.as_ref().unwrap();
    assert!(
        system.routes.is_empty() && system.assignments.is_empty() && system.operations.is_empty()
    );
    assert_eq!(serde_json::to_value(&project)?, original);
    let after = editor.json()?;
    assert!(
        editor
            .apply_with_project(Edit::AddAllFromStand, Some(&project))
            .is_err()
    );
    assert_eq!(editor.json()?, after);
    Ok(())
}

#[test]
fn stand_start_rejects_invalid_batches_without_leaving_nodes_or_consuming_ids() -> Result<()> {
    let mut project = crate::project::Project::from_factory(include_bytes!(
        "../../examples/production-cell.factory"
    ))?;
    let mut editor = Editor::parse(&Editor::empty_technology("Test"))?;
    let initial = editor.json()?;
    let ineligible = project.parts[1].id.as_str();
    for ids in [
        vec![],
        vec!["cnc", "cnc"],
        vec!["source", "missing"],
        vec!["cnc", ineligible],
    ] {
        let action = Edit::AddFromStand {
            equipment: ids.into_iter().map(str::to_owned).collect(),
        };
        assert!(editor.apply_with_project(action, Some(&project)).is_err());
        assert_eq!(editor.json()?, initial);
    }
    assert!(editor.apply(Edit::AddAllFromStand).is_err());
    project
        .parts
        .iter_mut()
        .find(|p| p.id == "reject_exit")
        .unwrap()
        .name
        .clear();
    assert!(
        editor
            .apply_with_project(Edit::AddAllFromStand, Some(&project))
            .is_err()
    );
    assert_eq!(editor.json()?, initial);
    project.parts.clear();
    assert!(
        editor
            .apply_with_project(Edit::AddAllFromStand, Some(&project))
            .is_err()
    );
    assert_eq!(editor.json()?, initial);
    Ok(())
}

#[path = "planning/tests.rs"]
mod planning_tests;
