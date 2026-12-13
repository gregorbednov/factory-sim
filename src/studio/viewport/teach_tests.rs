use super::*;
use crate::runtime::{Action, Runtime};
use crate::sim::Simulation;
use crate::studio::robot_editor::geometry::Geometry;
use anyhow::Result;
use std::path::Path;

fn arm() -> Result<Arc<Arm>> {
    Geometry::stand_arm(Path::new("examples/robotics/ur5e-cell.factory"))
}

#[test]
fn manipulator_access_warning_tracks_collaboration_flag() -> Result<()> {
    let mut project = Project::empty("Access");
    project.parts.push(serde_json::from_value(serde_json::json!({
        "id":"op", "name":"Operator", "position":[4., 0., 0.], "kind":"staff",
        "staff":{"role":"operator", "area":"shop"}
    }))?);
    let mut sim = Simulation::new(project)?;
    let mut robot = StandRobot {
        collaborative: false,
        arm: arm()?,
        base: [0.; 3],
        table: None,
        yaw: 0.,
        points: vec![],
    };
    sim.set_robot("arm".into(), Some(robot.clone()))?;
    assert_eq!(sim.snapshot().robot_access, ["arm"]);
    robot.collaborative = true;
    sim.set_robot("arm".into(), Some(robot))?;
    assert!(sim.snapshot().robot_access.is_empty());
    let json = serde_json::to_string(&sim.project)?;
    let restored: Project = serde_json::from_str(&json)?;
    assert!(restored.robots["arm"].collaborative);
    Ok(())
}

#[test]
fn robot_on_rotated_table_follows_edits_and_keeps_program_after_reload() -> Result<()> {
    let mut project = Project::empty("Mount");
    let package = crate::project::equipment_package::builtins()
        .iter()
        .find(|p| p.id == "factory-reinforced-table")
        .unwrap();
    package.place(&mut project, "table".into(), [1., 0.2, -2.], 90.)?;
    let view = View::new(
        Rect::from_min_size(Pos2::ZERO, Vec2::new(900., 700.)),
        &Camera::default(),
    );
    // Offset along the table's long axis, outside the footprint of an unrotated table.
    let point = Vec3::new(1.1, 1.05, -2.7);
    let mut teach = Teach::default();
    teach.place(Placement::New(arm()?), &project, view, view.project(point));
    let (id, mut robot) = teach.change.take().unwrap();
    assert_eq!(robot.table.as_deref(), Some("table"));
    assert!(Vec3::from(robot.base).distance(point) < 1e-5);
    assert_eq!(robot.yaw, 90.);
    let program = vec![robot.arm.kin()?.home()];
    robot.points.clone_from(&program);
    project.robots.insert(id.clone(), robot);
    project.move_part(0, [3., 0.3, 2.], 0.);
    let robot = &project.robots[&id];
    assert!(Vec3::from(robot.base).distance(Vec3::new(3.7, 1.15, 2.1)) < 1e-5);
    assert_eq!(robot.yaw, 0.);
    let mut part = project.parts[0].clone();
    if let PartKind::Equipment { size, .. } = &mut part.kind {
        *size = [0.8, 1.2, 0.4];
    }
    project.replace_part(0, part)?;
    let mounted = &project.robots[&id];
    assert!(mounted.base[0] < 3.4 && (mounted.base[1] - 1.5).abs() < 1e-5);
    assert!(TableTop::of(&project.parts[0]).unwrap().contains_mount(mounted));
    let mut too_small = project.parts[0].clone();
    if let PartKind::Equipment { size, .. } = &mut too_small.kind {
        *size = [0.01, 1.2, 0.01];
    }
    let before = serde_json::to_value(&project)?;
    assert!(project.replace_part(0, too_small).is_err());
    assert_eq!(serde_json::to_value(&project)?, before);
    assert!(TableTop::of(&project.parts[0]).unwrap().contains_mount(&project.robots[&id]));
    let tmp = tempfile::tempdir()?;
    let file = tmp.path().join("table.factory");
    project.save(&file)?;
    let mut loaded = Project::load(&file)?;
    assert_eq!(loaded.robots[&id].table.as_deref(), Some("table"));
    assert_eq!(loaded.robots[&id].points, program);
    let mut sim = Simulation::new(loaded.clone())?;
    sim.step();
    assert_eq!(sim.snapshot().robots[&id].next, 1);
    teach.place(
        Placement::Existing(id.clone()),
        &loaded,
        view,
        view.project(Vec3::ZERO),
    );
    let (_, moved) = teach.change.take().unwrap();
    assert!(moved.table.is_none());
    assert_eq!(moved.base[1], 0.);
    assert_eq!(moved.points, program);
    assert!(loaded.remove_part("table"));
    assert!(loaded.robots[&id].table.is_none());
    assert_eq!(loaded.robots[&id].base[1], 0.);
    loaded.validate()?;
    Ok(())
}

#[test]
fn legacy_overhang_survives_table_move_and_roundtrip() -> Result<()> {
    let mut project = Project::empty("Legacy mount");
    crate::project::equipment_package::builtins().iter()
        .find(|p| p.id == "factory-reinforced-table").unwrap()
        .place(&mut project, "table".into(), [0., 0., 0.], 0.)?;
    let PartKind::Equipment { size, .. } = project.parts[0].kind else { unreachable!() };
    let robot = StandRobot { arm: arm()?, base: [size[0]/2., size[1], 0.],
        yaw: 0., collaborative: false, table: Some("table".into()), points: vec![] };
    assert!(robot.validate(&project).is_ok());
    assert!(robot.validate_mount(&project).is_err());
    project.robots.insert("robot-1".into(), robot.clone());
    project.move_part(0, [1., 0.2, 2.], 90.);
    let moved = &project.robots["robot-1"];
    assert!((moved.base[0]-1.).abs() < 1e-5);
    assert!((moved.base[2]-(2.-size[0]/2.)).abs() < 1e-5);
    assert!((moved.base[1]-(0.2+size[1])).abs() < 1e-5);
    assert_eq!(moved.yaw, 90.);
    assert!(moved.validate_mount(&project).is_err());
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("legacy.factory");
    project.save(&file)?;
    let loaded = Project::load(&file)?;
    assert_eq!(loaded.robots["robot-1"].base, moved.base);
    assert_eq!(loaded.robots["robot-1"].table, moved.table);
    let mut sim = Simulation::new(loaded)?;
    let mut changed = moved.clone();
    changed.base[2] += 0.001;
    assert!(sim.set_robot("robot-1".into(), Some(changed)).is_err());
    Ok(())
}

#[test]
fn crate_rests_on_resized_tabletop() -> Result<()> {
    let mut project = Project::empty("Table collision");
    crate::project::equipment_package::builtins()
        .iter()
        .find(|p| p.id == "factory-reinforced-table")
        .unwrap()
        .place(&mut project, "table".into(), [1., 0., 1.], 90.)?;
    if let PartKind::Equipment { size, .. } = &mut project.parts[0].kind {
        *size = [2., 1.2, 0.8];
    }
    project.parts.push(Part {
        id: "crate".into(),
        name: "Crate".into(),
        position: [1., 1.8, 1.7],
        yaw: 0.,
        product: None,
        accumulator_capacity: None,
        kind: PartKind::Crate {
            size: [0.2; 3],
            mass: 1.,
        },
    });
    let mut sim = Simulation::new(project)?;
    for _ in 0..240 {
        sim.step();
    }
    let rest = sim.snapshot().parcels[0].position[1];
    assert!((rest - 1.3).abs() < 0.015, "crate center at {rest}");
    Ok(())
}

#[test]
fn teaching_on_pause_preserves_stand_and_resumes_the_edited_program() -> Result<()> {
    let arm = arm()?;
    let mut project = Project::demo();
    project.drivers.clear();
    let runtime = Runtime::new(Simulation::new(project.clone())?)?;
    let h = &runtime.handle;
    h.execute(Action::Step(30))?;
    let before = h.snapshot();
    let kin = arm.kin()?;
    let home = kin.home();
    let mut first = home.clone();
    first[0] += 0.4;
    let mut second = first.clone();
    second[0] -= 0.6;
    let mut robot = StandRobot {
        collaborative: false,
        arm,
        base: [4., 0., 3.],
        table: None,
        yaw: 35.,
        points: vec![first.clone()],
    };
    let id = "robot-1".to_string();
    h.execute(Action::SetRobot(id.clone(), Some(robot.clone())))?;
    let added = h.snapshot();
    assert_eq!(added.tick, before.tick);
    assert_eq!(
        serde_json::to_value(&added.parcels)?,
        serde_json::to_value(&before.parcels)?
    );
    h.execute(Action::Step(1))?;
    let partial = h.snapshot().robots[&id].joints.clone();
    assert!(partial[0] > home[0] && partial[0] < first[0]);
    robot.points.push(second.clone());
    h.execute(Action::SetRobot(id.clone(), Some(robot.clone())))?;
    assert_eq!(h.snapshot().robots[&id].joints, partial);
    assert_eq!(h.snapshot().tick, before.tick + 1);
    h.execute(Action::Step(400))?;
    assert_eq!(h.snapshot().robots[&id].joints, second);
    assert_eq!(h.snapshot().robots[&id].next, 2);
    robot.points[1] = home.clone();
    h.execute(Action::SetRobot(id.clone(), Some(robot.clone())))?;
    assert_eq!(h.snapshot().robots[&id].next, 1);
    h.execute(Action::Run)?;
    assert!(h.execute(Action::SetRobot(id.clone(), None)).is_err());
    h.execute(Action::Pause)?;
    h.execute(Action::Step(400))?;
    assert_eq!(h.snapshot().robots[&id].joints, home);
    project.robots.insert(id.clone(), robot);
    let tmp = tempfile::tempdir()?;
    let file = tmp.path().join("stand.factory");
    project.save(&file)?;
    let loaded = Project::load(&file)?;
    let mut sim = Simulation::new(loaded)?;
    assert_eq!(sim.robots[&id].next, 0);
    for _ in 0..400 {
        sim.step();
    }
    assert_eq!(sim.robots[&id].next, 2);
    h.execute(Action::SetRobot(id.clone(), None))?;
    assert!(!h.snapshot().robots.contains_key(&id));
    Ok(())
}

#[test]
fn pointer_places_arm_and_teaches_tcp_and_base_on_the_stand() -> Result<()> {
    let ctx = egui::Context::default();
    let mut teach = Teach::default();
    let mut project = Project::empty("Teach");
    let snapshot = Simulation::new(project.clone())?.snapshot();
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(900., 700.));
    let camera = Camera::default();
    let pointer_button = |pos, pressed| egui::Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: egui::Modifiers::NONE,
    };
    let frame = |teach: &mut Teach, project: &Project, selected: Option<&str>, events| {
        let mut view = View::new(rect, &camera);
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(rect),
                events,
                ..Default::default()
            },
            |ui| {
                let (rect, response) =
                    ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
                view = View::new(rect, &camera);
                let mut out = Interaction {
                    selection: None,
                    movement: None,
                    library_drop: None,
                };
                teach.input(
                    ui, &response, view, project, &snapshot, selected, true, &mut out,
                );
            },
        );
        output.textures_delta.clear();
        view
    };
    teach.begin_place(arm()?);
    let pointer = rect.center();
    let view = frame(&mut teach, &project, None, vec![]);
    frame(
        &mut teach,
        &project,
        None,
        vec![
            egui::Event::PointerMoved(pointer),
            pointer_button(pointer, true),
        ],
    );
    frame(
        &mut teach,
        &project,
        None,
        vec![pointer_button(pointer, false)],
    );
    let (id, robot) = teach.change.take().expect("floor click places robot");
    let base = Vec3::from(robot.base);
    assert!(pointer.distance(view.project(base)) < 0.01 && base.y == 0.);
    project.robots.insert(id.clone(), robot);
    let at = pointer + egui::vec2(46., 23.);
    frame(
        &mut teach,
        &project,
        None,
        vec![egui::Event::PointerMoved(at), pointer_button(at, true)],
    );
    egui::DragAndDrop::set_payload(&ctx, project.robots[&id].arm.clone());
    frame(&mut teach, &project, None, vec![pointer_button(at, false)]);
    let (drop_id, dropped) = teach
        .change
        .take()
        .expect("dropping a catalog card places the robot");
    assert_ne!(drop_id, id);
    assert!(view.project(dropped.base.into()).distance(at) < 0.01);
    let selection = Some(id.as_str());
    frame(&mut teach, &project, selection, vec![]);
    let robot = &project.robots[&id];
    let kin = robot.arm.kin()?;
    // The distributed UR5e starts with its elbow straight and wrist axes aligned.
    let home = kin.home();
    let home_tcp = kin.poses(&home)?.1;
    let mut inward = home_tcp;
    inward.translation.vector.x -= 0.21 * inward.translation.vector.x.signum();
    let bent = kin.inverse(&home, inward, false)?;
    let attained = kin.poses(&bent)?.1;
    assert!((attained.translation.vector - inward.translation.vector).norm() < 0.0005);
    assert!(attained.rotation.angle_to(&inward.rotation) < 0.005);
    let mut outside = home_tcp;
    outside.translation.vector.z += 100.;
    assert!(kin.inverse(&home, outside, false).is_err());
    let seed = vec![0.12, -0.82, 1.1, -0.6, 0.6, 0.3];
    let tcp = kin.poses(&seed)?.1;
    teach.draft = Some(seed.clone());
    let center = base + robot_rotation(robot.yaw) * pos(&tcp);
    let drag = |teach: &mut Teach, from: Pos2, to: Pos2| {
        frame(
            teach,
            &project,
            selection,
            vec![egui::Event::PointerMoved(from), pointer_button(from, true)],
        );
        frame(
            teach,
            &project,
            selection,
            vec![egui::Event::PointerMoved(to)],
        );
        frame(teach, &project, selection, vec![pointer_button(to, false)]);
    };
    let axis = handle(view, center, 0);
    let from = view.project(center) + axis * 0.8;
    drag(&mut teach, from, from + axis * 0.12);
    assert!(!teach.unreachable && teach.draft.as_ref() != Some(&seed));
    let after = kin.poses(teach.draft.as_ref().unwrap())?.1;
    assert!(after.rotation.angle_to(&tcp.rotation) < 0.006);
    let delta = robot_rotation(robot.yaw) * (pos(&after) - pos(&tcp));
    assert!(
        (delta.x - 64. * 0.12 / view.scale).abs() < 0.001
            && delta.y.abs() < 0.001
            && delta.z.abs() < 0.001
    );
    let center = base + robot_rotation(robot.yaw) * pos(&after);
    teach.mode = Mode::Rotate;
    let ring = ring(view, center, 1);
    drag(&mut teach, ring[5], ring[7]);
    assert!(!teach.unreachable);
    let turned = kin.poses(teach.draft.as_ref().unwrap())?.1;
    assert!((pos(&turned) - pos(&after)).length() < 0.001);
    assert!(turned.rotation.angle_to(&after.rotation) > 0.15);
    teach.mode = Mode::Base;
    let axis = handle(view, base, 0);
    let from = view.project(base) + axis * 0.8;
    drag(&mut teach, from, from + axis * 0.3);
    let (_, moved) = teach
        .change
        .take()
        .expect("base move is committed on release");
    assert!((moved.base[0] - base.x - 64. * 0.3 / view.scale).abs() < 0.001);
    Ok(())
}
