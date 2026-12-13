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

    // Allowed origin interval after projecting the stationary assembly into table coordinates.
    // None means unknown geometry or an assembly larger than the table.
    fn mount_bounds(&self, vertices: &[[f64; 3]], yaw: f32) -> Option<([f64; 2], [f64; 2])> {
        if vertices.len() < 3 || !yaw.is_finite() || !self.yaw.is_finite()
            || !self.center.iter().all(|v| v.is_finite())
            || !self.half.iter().all(|v| v.is_finite() && *v > 0.) {
            return None;
        }
        let (s, c) = ((yaw as f64 - self.yaw as f64).to_radians()).sin_cos();
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for &[x, y, z] in vertices {
            if ![x, y, z].iter().all(|v| v.is_finite()) { return None; }
            // URDF (x,y,z) -> stand (x,z,-y), then relative yaw.
            let q = [c*x - s*y, -s*x - c*y];
            for i in 0..2 { min[i] = min[i].min(q[i]); max[i] = max[i].max(q[i]); }
        }
        // Reject point/line projections in the URDF horizontal plane.
        let a = vertices[0];
        let b = vertices.iter().max_by(|u, v| {
            let dist = |p: &[f64; 3]| (p[0]-a[0]).hypot(p[1]-a[1]);
            dist(u).total_cmp(&dist(v))
        })?;
        let dx = b[0]-a[0];
        let dy = b[1]-a[1];
        let length = dx.hypot(dy);
        if !length.is_finite() || length <= 1e-9 || !vertices.iter().any(|p| {
            ((dx/length)*(p[1]-a[1]) - (dy/length)*(p[0]-a[0])).abs() > 1e-9
        }) { return None; }
        // Keep the legacy invariant that the origin itself lies on the table.
        let lo = std::array::from_fn(|i| (-self.half[i] as f64 - min[i]).max(-self.half[i] as f64));
        let hi = std::array::from_fn(|i| (self.half[i] as f64 - max[i]).min(self.half[i] as f64));
        (0..2).all(|i| lo[i] <= hi[i]).then_some((lo, hi))
    }

    pub(crate) fn contains_mount(&self, robot: &StandRobot) -> bool {
        let Ok(kin) = robot.arm.kin() else { return false; };
        let Some((lo, hi)) = self.mount_bounds(&kin.mounting, robot.yaw) else { return false; };
        let p = self.local(robot.base);
        (robot.base[1] - self.height()).abs() <= 1e-4
            && (0..2).all(|i| (p[i] as f64) >= lo[i] - 1e-4 && (p[i] as f64) <= hi[i] + 1e-4)
    }

    pub(crate) fn clamp_mount(&self, robot: &StandRobot, point: [f32; 3]) -> Option<[f32; 3]> {
        if !point.iter().all(|v| v.is_finite()) { return None; }
        let (lo, hi) = self.mount_bounds(&robot.arm.kin().ok()?.mounting, robot.yaw)?;
        let p = self.local(point);
        let [x, z] = std::array::from_fn(|i| (p[i] as f64).clamp(lo[i], hi[i]) as f32);
        let (s, c) = self.yaw.to_radians().sin_cos();
        Some([self.center[0] + c*x + s*z, self.height(), self.center[2] - s*x + c*z])
    }

    pub(crate) fn same_horizontal_size(&self, other: &Self) -> bool {
        self.half == other.half
    }

    fn at(&self, [x, z]: [f32; 2]) -> [f32; 3] {
        let (s, c) = self.yaw.to_radians().sin_cos();
        [
            self.center[0] + c * x + s * z,
            self.height(),
            self.center[2] - s * x + c * z,
        ]
    }
}

#[cfg(test)]
mod mounting_tests {
    use super::*;
    #[test]
    fn mounting_bounds_are_rotation_and_offset_aware() {
        let top = TableTop { center: [0., 1., 0.], half: [0.2, 0.1], yaw: 30. };
        let vertices = [[-0.08, -0.04, 0.], [0.12, 0.04, 0.], [-0.08, 0.04, 0.], [0.12, -0.04, 0.]];
        let (lo, hi) = top.mount_bounds(&vertices, 30.).unwrap();
        assert!((lo[0] + 0.12).abs() < 1e-7);
        assert!((hi[0] - 0.08).abs() < 1e-7);
        let (lo, hi) = top.mount_bounds(&vertices, 120.).unwrap();
        for (actual, expected) in lo.into_iter().chain(hi).zip([-0.16, 0.02, 0.16, 0.02]) {
            assert!((actual - expected).abs() < 1e-7, "{actual} != {expected}");
        }
        let (lo, hi) = top.mount_bounds(&vertices, 75.).unwrap();
        let k = 2_f64.sqrt().recip();
        for (actual, expected) in lo.into_iter().chain(hi).zip([
            -0.2 + 0.12*k, -0.1 + 0.16*k, 0.2 - 0.16*k, 0.1 - 0.12*k,
        ]) {
            assert!((actual - expected).abs() < 1e-7, "{actual} != {expected}");
        }
        assert!(top.mount_bounds(&[], 30.).is_none());
        assert!(top.mount_bounds(&vertices, f32::NAN).is_none());
        assert!(top.mount_bounds(&[[0.,0.,0.], [1.,1.,0.], [2.,2.,0.]], 30.).is_none());
        assert!(top.mount_bounds(&[[0.,0.,0.]; 3], 30.).is_none());
        let shifted = [[0.12, -0.02, 0.], [0.18, -0.02, 0.], [0.12, 0.02, 0.]];
        let (lo, hi) = top.mount_bounds(&shifted, 30.).unwrap();
        assert!((lo[0] + 0.2).abs() < 1e-7);
        assert!((hi[0] - 0.02).abs() < 1e-7);
        let small = TableTop { half: [0.01, 0.01], ..top };
        assert!(small.mount_bounds(&vertices, 30.).is_none());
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
    pub(crate) collision: Vec<(String, parry3d::shape::SharedShape)>,
    chains: Mutex<Chains>,
    limits: Vec<(f64, f64, f64)>,
    // Collision vertices of the fixed assembly in URDF root coordinates.
    mounting: Vec<[f64; 3]>,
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
        // Mesh vertices already include collision origin and scale (stand_arm).
        // Traverse only fixed joints; empty root links are common in URDF.
        use k::nalgebra::{Translation3, UnitQuaternion, Point3};
        let root = *links.iter().find(|&&name| !parents.contains_key(name))
            .context("Missing robot root")?;
        let mut fixed = BTreeMap::from([(root, Isometry3::<f64>::identity())]);
        for _ in 0..links.len() {
            let mut added = false;
            for joint in &robot.joints {
                if joint.joint_type != urdf_rs::JointType::Fixed || fixed.contains_key(joint.child.link.as_str()) {
                    continue;
                }
                if let Some(parent) = fixed.get(joint.parent.link.as_str()) {
                    let [x, y, z] = joint.origin.xyz.0;
                    let [r, p, w] = joint.origin.rpy.0;
                    let pose = *parent * Isometry3::from_parts(
                        Translation3::new(x, y, z), UnitQuaternion::from_euler_angles(r, p, w));
                    fixed.insert(joint.child.link.as_str(), pose);
                    added = true;
                }
            }
            if !added { break; }
        }
        let mut mounting = Vec::new();
        for (link, mesh) in &self.meshes {
            if let Some(pose) = fixed.get(link.as_str()) {
                for v in &mesh.positions {
                    let p = pose.transform_point(&Point3::new(v[0] as f64, v[1] as f64, v[2] as f64));
                    mounting.push([p.x, p.y, p.z]);
                }
            }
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
            collision: self.meshes.iter().filter_map(|(link, mesh)|
                mesh.collision_shape().map(|shape| (link.clone(), shape))).collect(),
            mounting,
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
        let mut moved = self.clone();
        moved.yaw += new.yaw - old.yaw;
        let target = new.at(old.local(self.base));
        let base = if old.same_horizontal_size(new) {
            target
        } else {
            new.clamp_mount(&moved, target).unwrap_or(target)
        };
        (base, moved.yaw)
    }

    pub(crate) fn validate_mount(&self, project: &Project) -> Result<()> {
        if let Some(id) = &self.table {
            ensure!(project.parts.iter().find(|p| &p.id == id)
                .and_then(TableTop::of).is_some_and(|t| t.contains_mount(self)),
                "Robot mounting envelope does not fit table {id} (or geometry is missing)");
        }
        Ok(())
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
