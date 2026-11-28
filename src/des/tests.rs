use super::{editor::place_equipment, *};

fn example() -> Scenario {
    Scenario::parse(include_str!("../../examples/des-line.json")).unwrap()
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

fn parallel_assembly() -> Scenario {
    Scenario::parse(include_str!("../../examples/des-assembly.json")).unwrap()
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
