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
        arm,
        base: [4., 0., 3.],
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
