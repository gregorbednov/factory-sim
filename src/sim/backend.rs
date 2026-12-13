//! Headless model backends. The caller owns the clock and advances each isolated world.
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    process::Command,
};

use anyhow::{Context, Result, bail, ensure};
use clap::ValueEnum;
use rapier3d::prelude::*;
use roxmltree::{Document, Node};
use serde::{Deserialize, Serialize};

use super::native_world::World;
use crate::model_io::ModelDocument;
use crate::robotics::workcell::{Cell, Sample};

mod gazebo_system;
mod payload;
pub use payload::Payload;
pub(crate) mod kinematic;
mod world_commands;
pub use world_commands::WorldCommand;

pub(crate) const GAZEBO_WORKER: &[u8] = include_bytes!("../../adapters/gazebo/worker.py");
pub(crate) const GAZEBO_WORKCELL: &[u8] = include_bytes!("../../adapters/gazebo/workcell.py");

const GAZEBO_GRAVITY_Z_M_S2: f64 = -10.0;

pub const STEP_NS: u64 = 1_000_000;
const MAX_STEPS: u32 = 1_000_000;

#[derive(Clone, Copy, Debug, ValueEnum, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Native,
    Gazebo,
    Kinematic,
}

pub type Commands = BTreeMap<String, f64>;

#[derive(Serialize, Deserialize)]
pub struct BodyState {
    pub position: [f64; 3],
    pub quaternion_xyzw: [f64; 4],
}

#[derive(Serialize, Deserialize)]
pub struct State {
    pub tick: u64,
    pub time_ns: u64,
    pub bodies: BTreeMap<String, BodyState>,
    pub joints: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub joint_velocities: Commands,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub applied_servo_efforts: Commands,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<Sample>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "backend", rename_all = "snake_case", deny_unknown_fields)]
pub enum PhysicsCheckpoint {
    Kinematic { tick: u64, joints: Commands },
}
impl PhysicsCheckpoint {
    pub fn tick(&self) -> u64 {
        match self {
            Self::Kinematic { tick, .. } => *tick,
        }
    }
}

pub trait PhysicsBackend {
    fn checkpoint(&self) -> Result<PhysicsCheckpoint> {
        bail!("physics backend does not expose checkpoints")
    }
    fn restore(&mut self, _: &PhysicsCheckpoint, _: &Commands) -> Result<State> {
        bail!("physics backend does not expose checkpoints")
    }
    fn version(&self) -> &str;
    fn current_state(&self) -> Option<State> {
        None
    }
    fn world_command(&mut self, _: WorldCommand) -> Result<serde_json::Value> {
        bail!("this backend does not expose interactive rigid-body commands")
    }
    fn set_gripper(&mut self, _: bool) -> Result<()> {
        bail!("backend does not support a gripper")
    }
    fn servo_tick(&mut self, _: &Commands) -> Result<State> {
        bail!("effort-limited servo requires Gazebo")
    }
    fn advance(&mut self, ticks: u32, velocities: &Commands) -> Result<State>;
}

pub fn velocities(args: &[String]) -> Result<Commands> {
    let mut result = BTreeMap::new();
    for arg in args {
        let (joint, rate) = arg.split_once('=').context("expected JOINT=VALUE")?;
        let rate: f64 = rate.parse()?;
        ensure!(
            !joint.is_empty()
                && rate.is_finite()
                && result.insert(joint.to_owned(), rate).is_none(),
            "duplicate joint or invalid joint command"
        );
    }
    Ok(result)
}

fn child<'a, 'd>(n: Node<'a, 'd>, name: &str) -> Option<Node<'a, 'd>> {
    n.children().find(|c| c.has_tag_name(name))
}

fn required<'a, 'd>(n: Node<'a, 'd>, name: &str) -> Result<Node<'a, 'd>> {
    child(n, name).with_context(|| format!("{} requires {name}", n.tag_name().name()))
}

fn named<'a>(n: Node<'a, '_>) -> Result<&'a str> {
    n.attribute("name")
        .filter(|s| !s.is_empty())
        .context("missing entity name")
}

fn numbers<const N: usize>(node: Node<'_, '_>) -> Result<[f32; N]> {
    let values = node
        .text()
        .unwrap_or("")
        .split_whitespace()
        .map(str::parse::<f32>)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    ensure!(
        values.iter().all(|v| v.is_finite()),
        "non-finite {}",
        node.tag_name().name()
    );
    values
        .try_into()
        .map_err(|_| anyhow::anyhow!("{} requires {N} numbers", node.tag_name().name()))
}

fn pose(node: Node<'_, '_>) -> Result<Isometry<Real>> {
    let Some(p) = child(node, "pose") else {
        return Ok(Isometry::identity());
    };
    ensure!(
        p.attributes().len() == 0,
        "native model runner requires poses in the default local frame and radians"
    );
    let [x, y, z, r, p, yaw] = numbers(p)?;
    Ok(Isometry::from_parts(
        Translation::new(x, y, z),
        Rotation::from_euler_angles(r, p, yaw),
    ))
}

fn allow(node: Node<'_, '_>, tags: &[&str], repeated: &[&str]) -> Result<()> {
    let mut seen = BTreeSet::new();
    for item in node.children().filter(|n| n.is_element()) {
        let tag = item.tag_name().name();
        ensure!(
            tags.contains(&tag) && (repeated.contains(&tag) || seen.insert(tag)),
            "native backend: unsupported or duplicate {tag} in {}",
            node.tag_name().name()
        );
    }
    Ok(())
}

fn mass(node: Node<'_, '_>) -> Result<MassProperties> {
    allow(node, &["mass", "pose", "inertia"], &[])?;
    ensure!(
        node.attributes().len() == 0,
        "native backend requires explicit mass properties"
    );
    let [mass] = numbers(required(node, "mass")?)?;
    ensure!(mass > 0., "mass must be positive");
    let inertia = required(node, "inertia")?;
    allow(inertia, &["ixx", "iyy", "izz", "ixy", "ixz", "iyz"], &[])?;
    let value = |name| -> Result<f32> { Ok(numbers::<1>(required(inertia, name)?)?[0]) };
    let cross = |name| -> Result<f32> {
        Ok(child(inertia, name)
            .map(numbers::<1>)
            .transpose()?
            .unwrap_or([0.])[0])
    };
    let (xy, xz, yz) = (cross("ixy")?, cross("ixz")?, cross("iyz")?);
    let tensor = nalgebra::Matrix3::new(
        value("ixx")?,
        xy,
        xz,
        xy,
        value("iyy")?,
        yz,
        xz,
        yz,
        value("izz")?,
    );
    ensure!(
        tensor.cholesky().is_some(),
        "inertia must be positive definite"
    );
    let frame = pose(node)?;
    let r = frame.rotation.to_rotation_matrix();
    Ok(MassProperties::with_inertia_matrix(
        frame.translation.vector.into(),
        mass,
        r.matrix() * tensor * r.matrix().transpose(),
    ))
}

fn collider(n: Node<'_, '_>) -> Result<ColliderBuilder> {
    allow(n, &["pose", "geometry", "surface"], &[])?;
    let geometry = required(n, "geometry")?;
    let children: Vec<_> = geometry.children().filter(|x| x.is_element()).collect();
    ensure!(children.len() == 1, "collision needs one geometry");
    let shape = children[0];
    let mut collider = match shape.tag_name().name() {
        "box" => {
            allow(shape, &["size"], &[])?;
            let [x, y, z] = numbers(required(shape, "size")?)?;
            ensure!(x > 0. && y > 0. && z > 0., "invalid box dimensions");
            ColliderBuilder::cuboid(x / 2., y / 2., z / 2.)
        }
        "sphere" => {
            allow(shape, &["radius"], &[])?;
            let [r] = numbers(required(shape, "radius")?)?;
            ensure!(r > 0., "invalid sphere radius");
            ColliderBuilder::ball(r)
        }
        name => bail!("native model backend cannot execute collision geometry {name}"),
    };
    let mut coefficient = 1.0;
    if let Some(surface) = child(n, "surface") {
        allow(surface, &["friction"], &[])?;
        if let Some(friction) = child(surface, "friction") {
            allow(friction, &["ode"], &[])?;
            if let Some(ode) = child(friction, "ode") {
                allow(ode, &["mu", "mu2"], &[])?;
                coefficient = child(ode, "mu")
                    .map(numbers::<1>)
                    .transpose()?
                    .unwrap_or([1.])[0];
                let second = child(ode, "mu2")
                    .map(numbers::<1>)
                    .transpose()?
                    .unwrap_or([1.])[0];
                ensure!(
                    second == coefficient && coefficient >= 0.,
                    "native model backend requires isotropic friction"
                );
            }
        }
    }
    collider = collider
        .position(pose(n)?)
        .density(0.)
        .friction(coefficient);
    Ok(collider)
}

struct Native {
    world: World,
    tick: u64,
    bodies: BTreeMap<String, RigidBodyHandle>,
}
impl Native {
    fn new(model: Node<'_, '_>) -> Result<Self> {
        allow(model, &["link", "pose", "static"], &["link"])?;
        ensure!(
            model.attributes().all(|a| a.name() == "name"),
            "native backend requires the model frame at its declared origin"
        );
        let fixed = match child(model, "static").and_then(|n| n.text()).map(str::trim) {
            None | Some("false" | "0") => false,
            Some("true" | "1") => true,
            _ => bail!("invalid static flag"),
        };
        let transform = pose(model)?;
        let mut world = World::empty(STEP_NS as f32 * 1e-9);
        let mut bodies = BTreeMap::new();
        for link in model.children().filter(|n| n.has_tag_name("link")) {
            allow(
                link,
                &["pose", "inertial", "collision", "visual"],
                &["collision", "visual"],
            )?;
            let mut body = if fixed {
                RigidBodyBuilder::fixed()
            } else {
                RigidBodyBuilder::dynamic()
                    .additional_mass_properties(mass(required(link, "inertial")?)?)
            };
            body = body.position(transform * pose(link)?);
            let handle = world.bodies.insert(body);
            ensure!(
                bodies.insert(named(link)?.into(), handle).is_none(),
                "duplicate link name"
            );
            for n in link.children().filter(|n| n.has_tag_name("collision")) {
                world
                    .colliders
                    .insert_with_parent(collider(n)?, handle, &mut world.bodies);
            }
        }
        ensure!(!bodies.is_empty(), "model has no physical links");
        Ok(Self {
            world,
            tick: 0,
            bodies,
        })
    }
}
impl PhysicsBackend for Native {
    fn version(&self) -> &str {
        concat!("Rapier ", env!("FACTORY_RAPIER_VERSION"))
    }
    fn current_state(&self) -> Option<State> {
        Some(self.snapshot())
    }
    fn world_command(&mut self, op: WorldCommand) -> Result<serde_json::Value> {
        self.command(op)
    }
    fn advance(&mut self, ticks: u32, velocities: &Commands) -> Result<State> {
        ensure!(
            (1..=MAX_STEPS).contains(&ticks) && velocities.is_empty(),
            "invalid steps or unsupported joint command for native model"
        );
        for _ in 0..ticks {
            self.world.advance(&vector![0., 0., -10.]);
        }
        self.tick += u64::from(ticks);
        Ok(self.snapshot())
    }
}
impl Native {
    fn snapshot(&self) -> State {
        let bodies = self
            .bodies
            .iter()
            .map(|(id, h)| {
                let p = self.world.bodies[*h].position();
                let q = p.rotation.quaternion();
                (
                    id.clone(),
                    BodyState {
                        position: [
                            p.translation.x.into(),
                            p.translation.y.into(),
                            p.translation.z.into(),
                        ],
                        quaternion_xyzw: [q.i.into(), q.j.into(), q.k.into(), q.w.into()],
                    },
                )
            })
            .collect();
        State {
            tick: self.tick,
            time_ns: self.tick * STEP_NS,
            bodies,
            joints: BTreeMap::new(),
            joint_velocities: Commands::new(),
            applied_servo_efforts: Commands::new(),
            cell: None,
        }
    }
}

struct Gazebo {
    step_ns: u64,
    version: String,
    gripper_closed: bool,
    worker: crate::worker::Worker,
    _directory: tempfile::TempDir,
    limits: BTreeMap<String, f64>,
    tick: u64,
}

/// Position and velocity bounds in SI units for a one-axis program.
pub fn axis_limits(doc: &ModelDocument) -> Result<BTreeMap<String, (f64, f64, f64)>> {
    if doc.sdf.is_empty() {
        return Ok(kinematic::Kinematic::new(doc)?.axes());
    }
    let xml = Document::parse(&doc.sdf)?;
    let model = required(xml.root_element(), "model")?;
    let mut axes = BTreeMap::new();
    for joint in model
        .children()
        .filter(|n| n.has_tag_name("joint") && n.attribute("type") != Some("fixed"))
    {
        let id = named(joint)?;
        ensure!(
            matches!(
                joint.attribute("type"),
                Some("revolute" | "prismatic" | "continuous")
            ),
            "unsupported joint {id}"
        );
        let limit = required(required(joint, "axis")?, "limit")?;
        let bound = |tag| -> Result<f64> {
            Ok(required(limit, tag)?
                .text()
                .context("empty limit")?
                .trim()
                .parse()?)
        };
        let (lower, upper) = if joint.attribute("type") == Some("continuous") {
            (f64::NEG_INFINITY, f64::INFINITY)
        } else {
            (bound("lower")?, bound("upper")?)
        };
        let velocity = bound("velocity")?;
        ensure!(
            lower < upper
                && velocity.is_finite()
                && velocity > 0.
                && axes.insert(id.into(), (lower, upper, velocity)).is_none(),
            "invalid or duplicate axis {id}"
        );
    }
    Ok(axes)
}

fn effort_limit(model: Node<'_, '_>, name: &str) -> Result<f64> {
    let joint = model.children()
        .find(|n| n.has_tag_name("joint") && n.attribute("name") == Some(name))
        .with_context(|| format!("unknown joint {name}"))?;
    ensure!(matches!(joint.attribute("type"), Some("prismatic" | "revolute" | "continuous")),
            "unsupported driven joint {name}");
    let bound = child(joint, "axis")
        .and_then(|a| child(a, "limit"))
        .and_then(|l| child(l, "effort"))
        .and_then(|e| e.text())
        .with_context(|| format!("missing effort limit on {name}"))?
        .trim().parse::<f64>()?;
    ensure!(bound != 0., "joint {name} has zero effort in the source model");
    ensure!(bound.is_finite() && bound > 0., "{name} requires a positive finite model effort limit");
    Ok(bound)
}

pub fn drive_limits(doc: &ModelDocument, commands: &Commands) -> Result<Commands> {
    if commands.is_empty() {
        return Ok(Commands::new());
    }
    let xml = Document::parse(&doc.sdf)?;
    let model = required(xml.root_element(), "model")?;
    commands.keys().map(|name| Ok((name.clone(), effort_limit(model, name)?))).collect()
}
fn check_commands(limits: &BTreeMap<String, f64>, commands: &Commands) -> Result<()> {
    for (name, rate) in commands {
        let limit = limits
            .get(name)
            .with_context(|| format!("unknown or uncontrolled joint {name}"))?;
        ensure!(
            rate.is_finite() && rate.abs() <= *limit,
            "{name} velocity exceeds model limit {limit}"
        );
    }
    Ok(())
}

impl Gazebo {
    fn layout(
        doc: &ModelDocument,
        model: Node<'_, '_>,
    ) -> Result<(Vec<String>, BTreeMap<String, f64>)> {
        let system = gazebo_system::System::inspect(doc, model)?;
        let mut links = Vec::new();
        let mut limits = BTreeMap::new();
        for n in model.descendants().filter(|n| n.is_element()) {
            if system.is_some() && n.ancestors().any(|p| p.has_tag_name("plugin")) {
                continue;
            }
            let tag = n.tag_name().name();
            ensure!(
                matches!(
                    tag,
                    "model"
                        | "link"
                        | "static"
                        | "pose"
                        | "inertial"
                        | "mass"
                        | "inertia"
                        | "ixx"
                        | "iyy"
                        | "izz"
                        | "ixy"
                        | "ixz"
                        | "iyz"
                        | "collision"
                        | "visual"
                        | "material"
                        | "ambient"
                        | "diffuse"
                        | "specular"
                        | "emissive"
                        | "geometry"
                        | "box"
                        | "sphere"
                        | "cylinder"
                        | "radius"
                        | "length"
                        | "size"
                        | "mesh"
                        | "uri"
                        | "scale"
                        | "joint"
                        | "axis"
                        | "xyz"
                        | "limit"
                        | "lower"
                        | "upper"
                        | "velocity"
                        | "effort"
                        | "dynamics"
                        | "friction"
                        | "damping"
                        | "spring_reference"
                        | "spring_stiffness"
                        | "frame"
                        | "child"
                        | "parent"
                        | "surface"
                        | "ode"
                        | "mu"
                        | "mu2"
                        | "self_collide"
                ),
                "Gazebo model runner has no enabled implementation for {tag}"
            );
            if tag == "model" {
                ensure!(n == model, "nested models require scoped state handling");
            }
            if tag == "link" {
                links.push(named(n)?.to_owned());
            }
            if tag == "uri" {
                let uri = n.text().unwrap_or("").trim();
                ensure!(
                    doc.resources.contains_key(uri),
                    "model resource unavailable: {uri}"
                );
                let ext = Path::new(uri)
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                ensure!(
                    matches!(ext.as_str(), "stl" | "dae"),
                    "unsupported runtime mesh {uri}"
                );
            }
            if tag == "joint" && n.attribute("type") != Some("fixed") {
                ensure!(
                    matches!(
                        n.attribute("type"),
                        Some("prismatic" | "revolute" | "continuous")
                    ),
                    "unsupported joint type on {}",
                    named(n)?
                );
                let bound = child(n, "axis")
                    .and_then(|a| child(a, "limit"))
                    .and_then(|a| child(a, "velocity"))
                    .and_then(|a| a.text())
                    .context("an explicit velocity limit is required")?
                    .trim()
                    .parse::<f64>()?;
                ensure!(
                    bound.is_finite()
                        && bound > 0.
                        && limits.insert(named(n)?.into(), bound).is_none(),
                    "invalid joint velocity limit or duplicate name"
                );
            }
        }
        ensure!(!links.is_empty(), "model has no links");
        Ok((links, limits))
    }

    fn new(
        doc: &ModelDocument,
        model: Node<'_, '_>,
        commands: &Commands,
        cell: Option<&Cell>,
        seed: u64,
        step_ns: u64,
    ) -> Result<Self> {
        let (links, limits) = Self::layout(doc, model)?;
        check_commands(&limits, commands)?;
        for name in commands.keys() {
            effort_limit(model, name)?;
        }
        let directory = tempfile::tempdir()?;
        doc.export(&directory.path().join("model"))?;
        let world_path = directory.path().join("world.sdf");
        std::fs::write(
            &world_path,
            format!(r#"<sdf version="1.11"><world name="factory">
<gravity>0 0 {GAZEBO_GRAVITY_Z_M_S2}</gravity><physics name="lockstep" type="ignored"><max_step_size>{}</max_step_size><real_time_factor>0</real_time_factor></physics>
<plugin filename="gz-sim-physics-system" name="gz::sim::systems::Physics"/>
<include><uri>model://model</uri><name>subject</name></include></world></sdf>"#, step_ns as f64 * 1e-9),
        )?;
        let interpreter =
            std::env::var_os("FACTORY_GAZEBO_PYTHON").unwrap_or_else(|| "python3".into());
        let worker = directory.path().join("worker.py");
        std::fs::write(&worker, GAZEBO_WORKER)?;
        if cell.is_some() {
            std::fs::write(
                directory.path().join("workcell.py"),
                GAZEBO_WORKCELL,
            )?;
        }
        let system = gazebo_system::System::inspect(doc, model)?;
        let isolated = system.is_some();
        let mut command = if let Some(system) = system {
            system.command(
                doc,
                directory.path(),
                &interpreter,
                cell.is_some_and(|c| c.record_contacts),
            )?
        } else {
            let mut cmd = Command::new(interpreter);
            cmd.arg("-u").arg(worker);
            cmd
        };
        let process = crate::worker::Worker::start("Gazebo", &mut command)?;
        let mut backend = Self {
            gripper_closed: false,
            step_ns,
            worker: process,
            version: String::new(),
            _directory: directory,
            limits,
            tick: 0,
        };
        let handshake=backend.worker.request(serde_json::json!({"world":if isolated {Path::new("/tmp/scene/world.sdf")} else {world_path.as_path()},"seed":seed,"cell":cell,"name":"subject","links":links,"joints":backend.limits.keys().collect::<Vec<_>>() }))?;
        ensure!(
            handshake["ready"] == true,
            "Gazebo worker failed to initialize"
        );
        backend.version = handshake["version"]
            .as_str()
            .context("missing Gazebo runtime identity")?
            .into();
        // Keep every axis observable, even when its drive has no usable rating.
        // A velocity target of zero still engages the drive to resist motion.
        backend.limits.retain(|name, _| effort_limit(model, name).is_ok());
        Ok(backend)
    }
}
/// Run an isolated joint-effort experiment. Undriven axes are passive.
pub fn run_efforts(
    doc: &ModelDocument,
    ticks: u32,
    requested: &Commands,
    step_us: u32,
) -> Result<(State, Commands, String)> {
    ensure!((1..=MAX_STEPS).contains(&ticks), "invalid step count");
    doc.validate()?;
    let xml = Document::parse(&doc.sdf).context("effort control requires a dynamic SDF model")?;
    let model = required(xml.root_element(), "model")?;
    let mut applied = Commands::new();
    for (name, value) in requested {
        let bound = effort_limit(model, name)?;
        ensure!(value.is_finite(), "expected finite effort on {name}");
        applied.insert(name.clone(), value.clamp(-bound, bound));
    }
    ensure!((1..=1_000_000).contains(&step_us), "invalid Gazebo time step");
    let mut world = Gazebo::new(doc, model, &Commands::new(), None, 0, u64::from(step_us) * 1000)?;
    let state = world.step(ticks, &Commands::new(), &applied)?;
    Ok((state, applied, world.version))
}

impl Gazebo {
    fn step(&mut self, ticks: u32, velocities: &Commands, efforts: &Commands) -> Result<State> {
        let result: State = serde_json::from_value(
            self.worker.request(serde_json::json!({"ticks":ticks,"velocities":velocities,"efforts":efforts,"gripper_closed":self.gripper_closed}))?,
        )?;
        self.tick += u64::from(ticks);
        ensure!(
            result.tick == self.tick && result.time_ns == self.tick * self.step_ns,
            "Gazebo clock diverged"
        );
        Ok(result)
    }
}
impl PhysicsBackend for Gazebo {
    fn version(&self) -> &str {
        &self.version
    }
    fn set_gripper(&mut self, closed: bool) -> Result<()> {
        self.gripper_closed = closed;
        Ok(())
    }
    fn servo_tick(&mut self, efforts: &Commands) -> Result<State> {
        let mut state = self.step(1, &Commands::new(), efforts)?;
        state.applied_servo_efforts = efforts.clone();
        Ok(state)
    }
    fn advance(&mut self, ticks: u32, velocities: &Commands) -> Result<State> {
        ensure!((1..=MAX_STEPS).contains(&ticks), "invalid step count");
        check_commands(&self.limits, velocities)?;
        self.step(ticks, velocities, &Commands::new())
    }
}
pub fn compatibility(doc: &ModelDocument) -> Result<BTreeMap<&'static str, serde_json::Value>> {
    let sdf = if doc.sdf.is_empty() {
        None
    } else {
        Some(Document::parse(&doc.sdf)?)
    };
    let model = sdf
        .as_ref()
        .and_then(|xml| child(xml.root_element(), "model"));
    let required_model = || model.context("this kinematic package contains no dynamic SDF");
    let results = [
        (
            "native",
            required_model().and_then(Native::new).map(|_| ()),
            "Rapier 3D",
        ),
        (
            "gazebo",
            required_model()
                .and_then(|m| Gazebo::layout(doc, m))
                .map(|_| ()),
            "Gazebo Harmonic and Python gz.sim8",
        ),
        (
            "kinematic",
            kinematic::Kinematic::new(doc).map(|_| ()),
            "k 0.32.0 / ideal URDF joint motion",
        ),
    ];
    Ok(results.into_iter().map(|(name, result, runtime)| (name, serde_json::json!({
        "model_compatible": result.is_ok(), "limitation": result.err().map(|e| format!("{e:#}")),
        "runtime":runtime, "dynamics":name!="kinematic", "step_ns":STEP_NS, "externally_clocked":true,
        "independent_instances":true,"reset_by_recreation":true,"checkpoint":name=="kinematic",
        "world_commands":if name=="native" { &["spawn_box","remove_body","set_force","apply_impulse","body_velocity","ray","contacts"][..] } else {&[][..]}
    }))).collect())
}

pub fn open(
    kind: Kind,
    doc: &ModelDocument,
    commands: &Commands,
) -> Result<Box<dyn PhysicsBackend>> {
    open_cell(kind, doc, commands, None, 0, STEP_NS)
}

pub fn open_cell(
    kind: Kind,
    doc: &ModelDocument,
    commands: &Commands,
    cell: Option<&Cell>,
    seed: u64,
    step_ns: u64,
) -> Result<Box<dyn PhysicsBackend>> {
    if let Some(cell) = cell {
        ensure!(
            matches!(kind, Kind::Gazebo),
            "the physical robot workcell requires Gazebo"
        );
        cell.validate(doc)?;
    }
    doc.validate()?;
    if kind == Kind::Kinematic {
        return Ok(Box::new(kinematic::Kinematic::new(doc)?));
    }
    ensure!(
        !doc.sdf.is_empty(),
        "kinematic URDF requires --backend kinematic"
    );
    let parsed = Document::parse(&doc.sdf)?;
    let model = required(parsed.root_element(), "model")?;
    match kind {
        Kind::Native => {
            ensure!(
                commands.is_empty(),
                "native rigid-model backend does not accept joint commands"
            );
            Ok(Box::new(Native::new(model)?))
        }
        Kind::Gazebo => Ok(Box::new(Gazebo::new(doc, model, commands, cell, seed, step_ns)?)),
        Kind::Kinematic => unreachable!(),
    }
}
