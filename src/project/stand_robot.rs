//! Kinematic robots sharing the production stand's fixed simulation clock.
use super::*;
use crate::product::Mesh;
use anyhow::{Context, Result, ensure};
use k::nalgebra::Isometry3;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct StandRobot {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collaborative: bool,
    pub arm: Arc<Arm>,
    pub base: [f32; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<String>,
    pub yaw: f32,
    pub points: Vec<Vec<f64>>,
}
/// Top surface in the stand's Y-up coordinates. Part yaw is measured in degrees.
pub(crate) struct TableTop {
    center: [f32; 3],
    half: [f32; 2],
    yaw: f32,
}

impl TableTop {
    pub fn of(part: &Part) -> Option<Self> {
        let PartKind::Equipment {
            equipment: Equipment::ReinforcedTable,
            size: [length, height, width],
            ..
        } = part.kind
        else {
            return None;
        };
        let [x, y, z] = part.position;
        Some(Self {
            center: [x, y + height, z],
            half: [length / 2., width / 2.],
            yaw: part.yaw,
        })
    }

    pub fn height(&self) -> f32 {
        self.center[1]
    }

    fn local(&self, [x, _, z]: [f32; 3]) -> [f32; 2] {
        let (s, c) = self.yaw.to_radians().sin_cos();
        let dx = x - self.center[0];
        let dz = z - self.center[2];
        [c * dx - s * dz, s * dx + c * dz]
    }

    pub fn contains(&self, point: [f32; 3]) -> bool {
        let [x, z] = self.local(point);
        (point[1] - self.height()).abs() <= 1e-4
            && x.abs() <= self.half[0] + 1e-4
            && z.abs() <= self.half[1] + 1e-4
    }

    #[cfg(feature = "studio")]
    pub(crate) fn clamp_base(&self, point: [f32; 3]) -> [f32; 3] {
        self.at(self.local(point))
    }

    fn at(&self, [x, z]: [f32; 2]) -> [f32; 3] {
        let x = x.clamp(-self.half[0], self.half[0]);
        let z = z.clamp(-self.half[1], self.half[1]);
        let (s, c) = self.yaw.to_radians().sin_cos();
        [
            self.center[0] + c * x + s * z,
            self.height(),
            self.center[2] - s * x + c * z,
        ]
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Arm {
    pub name: String,
    pub urdf: String,
    pub tip: String,
    pub meshes: Vec<(String, Arc<Mesh>)>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub notices: BTreeMap<String, String>,
    #[serde(skip)]
    kin: OnceLock<Result<Kinematics, String>>,
}
#[derive(Debug)]
pub struct Kinematics {
    pub(crate) reach: f32,
    chains: Mutex<Chains>,
    limits: Vec<(f64, f64, f64)>,
}
#[derive(Debug)]
struct Chains {
    tree: k::Chain<f64>,
    arm: k::SerialChain<f64>,
}
impl Arm {
    pub fn new(name: String, urdf: String, tip: String, meshes: Vec<(String, Arc<Mesh>)>) -> Self {
        Self {
            name,
            urdf,
            tip,
            meshes,
            notices: BTreeMap::new(),
            kin: OnceLock::new(),
        }
    }
    pub fn kin(&self) -> Result<&Kinematics> {
        self.kin
            .get_or_init(|| self.parse().map_err(|e| format!("{e:#}")))
            .as_ref()
            .map_err(|e| anyhow::anyhow!("{e}"))
    }
    fn parse(&self) -> Result<Kinematics> {
        let robot = urdf_rs::read_from_string(&self.urdf)?;
        let links: BTreeSet<_> = robot.links.iter().map(|l| l.name.as_str()).collect();
        ensure!(
            !links.is_empty() && links.len() <= 256 && links.len() == robot.links.len(),
            "Invalid robot links"
        );
        let parents: BTreeMap<_, _> = robot
            .joints
            .iter()
            .map(|j| (j.child.link.as_str(), j.parent.link.as_str()))
            .collect();
        ensure!(
            parents.len() == robot.joints.len() && parents.len() + 1 == links.len(),
            "Invalid joint tree"
        );
        for &link in &links {
            let mut at = link;
            for depth in 0..=links.len() {
                let Some(&up) = parents.get(at) else { break };
                ensure!(
                    links.contains(up) && depth < links.len(),
                    "Invalid joint parent or cycle"
                );
                at = up;
            }
        }
        let mut names = BTreeSet::new();
        for j in &robot.joints {
            ensure!(
                names.insert(&j.name)
                    && links.contains(j.child.link.as_str())
                    && j.mimic.is_none()
                    && j.origin
                        .xyz
                        .0
                        .iter()
                        .chain(&j.origin.rpy.0)
                        .all(|v| v.is_finite())
                    && matches!(
                        j.joint_type,
                        urdf_rs::JointType::Fixed
                            | urdf_rs::JointType::Continuous
                            | urdf_rs::JointType::Revolute
                            | urdf_rs::JointType::Prismatic
                    ),
                "Unsupported joint {}",
                j.name
            );
            if matches!(
                j.joint_type,
                urdf_rs::JointType::Revolute | urdf_rs::JointType::Prismatic
            ) {
                ensure!(
                    j.limit.lower.is_finite()
                        && j.limit.upper.is_finite()
                        && j.limit.lower < j.limit.upper,
                    "Invalid joint range for {}",
                    j.name
                );
            }
            if j.joint_type != urdf_rs::JointType::Fixed {
                ensure!(
                    j.axis.xyz.0.iter().all(|v| v.is_finite())
                        && j.axis.xyz.0.iter().map(|v| v * v).sum::<f64>() > 1e-12,
                    "Invalid joint axis"
                );
            }
        }
        let tree = k::Chain::<f64>::from(&robot);
        let chain =
            k::SerialChain::from_end(tree.find_link(&self.tip).context("Unknown tool link")?);
        ensure!(
            (1..=16).contains(&chain.dof()) && chain.dof() == tree.dof(),
            "Expected a serial robot arm"
        );
        let mut limits = Vec::new();
        for axis in chain.iter_joints() {
            let j = robot
                .joints
                .iter()
                .find(|j| j.name == axis.name)
                .context("Unknown robot joint")?;
            let (lo, hi) = if j.joint_type == urdf_rs::JointType::Continuous {
                (-f64::INFINITY, f64::INFINITY)
            } else {
                (j.limit.lower, j.limit.upper)
            };
            ensure!(
                lo < hi && j.limit.velocity.is_finite() && j.limit.velocity > 0.,
                "Invalid joint limits"
            );
            limits.push((lo, hi, j.limit.velocity));
        }
        for (link, m) in &self.meshes {
            ensure!(
                links.contains(link.as_str())
                    && m.positions.iter().flatten().all(|x| x.is_finite())
                    && m.triangles
                        .iter()
                        .flatten()
                        .all(|&i| (i as usize) < m.positions.len())
                    && m.normals
                        .as_ref()
                        .is_none_or(|n| n.len() == m.positions.len()),
                "Invalid robot link mesh"
            );
        }
        // Upper bound on the distance from the base to any link origin.
        // Include fixed tool offsets and the maximum travel of prismatic joints.
        let mut reach = 0.0_f64;
        for link in links {
            let mut at = link;
            let mut length = 0.;
            while let Some(j) = robot.joints.iter().find(|j| j.child.link == at) {
                length += j.origin.xyz.0.iter().map(|v| v * v).sum::<f64>().sqrt();
                if j.joint_type == urdf_rs::JointType::Prismatic {
                    length += j.limit.lower.abs().max(j.limit.upper.abs());
                }
                at = &j.parent.link;
            }
            reach = reach.max(length);
        }
        Ok(Kinematics {
            reach: reach as f32,
            chains: Mutex::new(Chains { tree, arm: chain }),
            limits,
        })
    }
}
impl Kinematics {
    pub fn home(&self) -> Vec<f64> {
        self.limits
            .iter()
            .map(|&(lo, hi, _)| 0f64.clamp(lo, hi))
            .collect()
    }
    pub fn valid(&self, q: &[f64]) -> bool {
        q.len() == self.limits.len()
            && q.iter()
                .zip(&self.limits)
                .all(|(x, (lo, hi, _))| x.is_finite() && x >= lo && x <= hi)
    }
    pub fn poses(&self, q: &[f64]) -> Result<(BTreeMap<String, Isometry3<f64>>, Isometry3<f64>)> {
        let chains = self.chains.lock().unwrap();
        chains.arm.set_joint_positions(q)?;
        let poses = chains
            .tree
            .iter()
            .zip(chains.tree.update_transforms())
            .filter_map(|(n, p)| Some((n.link().as_ref()?.name.clone(), p)))
            .collect();
        Ok((poses, chains.arm.end_transform()))
    }
    #[cfg(feature = "studio")]
    pub fn inverse(&self, seed: &[f64], target: Isometry3<f64>, rotate: bool) -> Result<Vec<f64>> {
        use k::nalgebra::{DMatrix, DVector};
        ensure!(self.valid(seed), "Invalid joint seed");
        let chains = self.chains.lock().unwrap();
        let chain = &chains.arm;
        let keep_orientation = rotate || chain.dof() >= 6;
        let rows = if keep_orientation { 6 } else { 3 };
        // Damped least squares keeps the wrist and elbow usable at singularities.
        // Bound each update so that a small pointer motion stays on a nearby branch.
        let damping = DMatrix::identity(rows, rows) * 0.0001;
        for offset in [0., 0.12, -0.12] {
            let mut joints: Vec<f64> = seed
                .iter()
                .zip(&self.limits)
                .enumerate()
                .map(|(i, (&q, &(lo, hi, _)))| {
                    let delta = if i % 2 == 0 { offset } else { -offset };
                    (q + delta).clamp(lo, hi)
                })
                .collect();
            for _ in 0..100 {
                chain.set_joint_positions(&joints)?;
                let actual = chain.end_transform();
                let p = target.translation.vector - actual.translation.vector;
                let w = (target.rotation * actual.rotation.inverse()).scaled_axis();
                if p.norm() < 0.0005 && (!keep_orientation || w.norm() < 0.005) {
                    return Ok(joints);
                }
                let residual =
                    DVector::from_iterator(rows, p.iter().chain(w.iter()).take(rows).copied());
                let jacobian = k::jacobian(chain);
                let j = jacobian.rows(0, rows);
                let Some(step) = (j * j.transpose() + &damping)
                    .cholesky()
                    .map(|system| j.transpose() * system.solve(&residual))
                else {
                    break;
                };
                let max = step.amax();
                if !max.is_finite() || max < 1e-9 {
                    break;
                }
                let scale = (0.20 / max).min(1.);
                for ((q, delta), &(lo, hi, _)) in
                    joints.iter_mut().zip(step.iter()).zip(&self.limits)
                {
                    *q = (*q + scale * delta).clamp(lo, hi);
                }
            }
        }
        anyhow::bail!("Target outside reach or joint limits")
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct ArmState {
    pub joints: Vec<f64>,
    pub next: usize,
}
impl StandRobot {
    pub(crate) fn on_edited_table(&self, old: &TableTop, new: &TableTop) -> ([f32; 3], f32) {
        (new.at(old.local(self.base)), self.yaw + (new.yaw - old.yaw))
    }

    pub fn validate(&self, project: &Project) -> Result<()> {
        if let Some(id) = &self.table {
            ensure!(
                project
                    .parts
                    .iter()
                    .find(|p| &p.id == id)
                    .and_then(TableTop::of)
                    .is_some_and(|t| t.contains(self.base)),
                "Robot base is outside its mounting table {id}"
            );
        }
        ensure!(
            self.base.iter().all(|v| v.is_finite()) && self.yaw.is_finite(),
            "Invalid robot base"
        );
        let kin = self.arm.kin()?;
        ensure!(
            self.points.iter().all(|q| kin.valid(q)),
            "Waypoint exceeds joint limits"
        );
        Ok(())
    }
    pub fn initial(&self) -> ArmState {
        ArmState {
            joints: self.arm.kin().expect("validated arm").home(),
            next: 0,
        }
    }
    pub fn advance(&self, state: &mut ArmState, dt: f64) {
        let Some(target) = self.points.get(state.next) else {
            return;
        };
        let kin = self.arm.kin().expect("validated arm");
        let duration = target
            .iter()
            .zip(&state.joints)
            .zip(&kin.limits)
            .map(|((a, b), (_, _, speed))| (a - b).abs() / speed)
            .fold(0., f64::max);
        if duration <= dt {
            state.joints.clone_from(target);
            state.next += 1;
        } else {
            for (q, t) in state.joints.iter_mut().zip(target) {
                *q += (t - *q) * dt / duration;
            }
        }
    }
}
