use super::*;
use crate::project::{Part, Project};
use serde_json::json;

fn box_model() -> Result<ModelDocument> {
    let mut scene = Project::empty("Robot program test");
    let part: Part = serde_json::from_value(json!({"id":"blank","name":"blank","kind":"crate",
        "position":[0,2,0],"size":[0.1,0.1,0.1],"mass":1}))?;
    scene.parts.push(part);
    ModelDocument::from_part(&scene, "blank")
}

#[test]
fn coincident_activations_sample_robot_before_plc_and_hold_until_next_robot_scan() -> Result<()> {
    let program = json!({
        "schema_version":1,"period_ticks":3,"horizon_ticks":100,
        "signals":{"ready":{"direction":"sensor","initial":false},"permit":{"direction":"actuator","initial":false}},
        "controllers":[{"id":"sequencer","backend":"mock","period_ticks":6,"program":"{\"Permit\":\"Ready\"}",
          "bindings":[{"signal":"Ready","tag":"ready","direction":"sensor","value_type":"bool"},
                      {"signal":"Permit","tag":"permit","direction":"actuator","value_type":"bool"}]}],
        "steps":[{"op":"wait_ticks","ticks":3},{"op":"set_signal","tag":"ready","value":true},
                 {"op":"wait_signal","tag":"permit","value":true},{"op":"wait_ticks","ticks":4}]});
    let doc = box_model()?;
    let first = execute(&doc, Kind::Native, &program)?;
    assert_eq!(first.completed_steps, [3, 6, 9, 15]);
    assert_eq!(
        first
            .signal_changes
            .iter()
            .map(|c| c.tick)
            .collect::<Vec<_>>(),
        [6, 6]
    );
    assert_eq!(
        serde_json::to_value(first)?,
        serde_json::to_value(execute(&doc, Kind::Native, &program)?)?
    );
    let mut stepped = Runner::new(&doc, Kind::Native, &program)?;
    stepped.step(1)?;
    assert_eq!(stepped.snapshot()["tick"], 1);
    let paused = stepped.snapshot();
    assert_eq!(stepped.snapshot(), paused);
    for n in [3, 1, 4, 2, 9] {
        stepped.step(n)?;
    }
    assert_eq!(
        serde_json::to_value(stepped.report()?)?,
        serde_json::to_value(execute(&doc, Kind::Native, &program)?)?
    );
    let mut shorter = program;
    shorter["horizon_ticks"] = 11.into();
    let short = execute(&doc, Kind::Native, &shorter)?;
    assert!(!short.completed && short.state.tick == 11);
    Ok(())
}

#[test]
fn native_world_edits_are_clock_neutral_and_visible_to_sensors() -> Result<()> {
    use backend::WorldCommand::*;
    let model = box_model()?;
    let mut world = backend::open(Kind::Native, &model, &Commands::new())?;
    world.world_command(SpawnBox {
        id: "part".into(),
        center_m: [7., 0., 2.],
        size_m: [1.; 3],
        mass_kg: 2.,
        friction: 0.5,
    })?;
    let ray = || Ray {
        origin_m: [7., 0., 5.],
        direction: [0., 0., -1.],
        max_distance_m: 6.,
    };
    let hit = world.world_command(ray())?;
    assert_eq!(hit["body"], "part");
    assert_eq!(hit["distance_m"], 2.5);
    let initial = world.current_state().unwrap();
    assert_eq!(initial.tick, 0);
    world.world_command(ApplyImpulse {
        id: "part".into(),
        impulse_ns: [2., 0., 0.],
    })?;
    world.world_command(SetForce {
        id: "part".into(),
        force_n: [2., 0., 0.],
    })?;
    world.advance(100, &Commands::new())?;
    let velocity = world.world_command(BodyVelocity { id: "part".into() })?;
    assert!((velocity["linear_m_s"][0].as_f64().unwrap() - 1.1).abs() < 1e-4);
    world.world_command(RemoveBody { id: "part".into() })?;
    assert!(world.world_command(ray())?.is_null());
    assert_eq!(world.current_state().unwrap().tick, 100);
    Ok(())
}

#[test]
fn disabled_device_marks_the_run_and_observations() -> Result<()> {
    let program = json!({"schema_version":1,"period_ticks":5,"horizon_ticks":20,"experiment_seed":123,
        "signals":{"bad":{"direction":"actuator","initial":false}},
        "controllers":[{"id":"faulty","backend":"state_machine","period_ticks":2,"on_error":"hold_and_disable",
          "program":json!({"initial_state":"idle","states":{"idle":{"outputs":{"Out":"2"}}}}).to_string(),
          "bindings":[{"tag":"bad","signal":"Out","value_type":"bool","direction":"actuator"}]}],
        "steps":[{"op":"wait_ticks","ticks":10}]});
    let report = execute(&box_model()?, Kind::Native, &program)?;
    assert!(report.check_completion().is_err());
    let file = report.observations("fixture")?;
    assert_eq!(file.replications[0].seed, "123");
    assert!(matches!(
        file.replications[0].failure.as_ref().map(|f| f.status),
        Some(crate::des::FailureStatus::ControllerError)
    ));
    assert_eq!(file.controllers[0].id, "faulty");
    Ok(())
}

#[test]
fn robot_program_preflight_rejects_unknown_axis_and_plc_output_writes() -> Result<()> {
    let doc = box_model()?;
    for op in [
        json!({"op":"set_signal","tag":"out","value":true}),
        json!({"op":"move_joints","positions":{"unknown":0.4},"speed":0.5,"acceleration":2,"tolerance":0.01}),
    ] {
        let program = json!({"schema_version":1,"period_ticks":2,"horizon_ticks":10,
            "signals":{"out":{"direction":"actuator","initial":false}},"steps":[op]});
        assert!(execute(&doc, Kind::Native, &program).is_err());
    }
    Ok(())
}
