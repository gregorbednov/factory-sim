//! Ideal joint-space motion and link transforms from URDF; no dynamics or contacts.
use super::*;
use urdf_rs::JointType;

pub(super) type Limits = BTreeMap<String, (f64, f64, f64)>;
pub(crate) struct Kinematic {
    chain: k::Chain<f64>,
    limits: Limits,
    names: Vec<String>,
    tick: u64,
}

impl Kinematic {
    pub(crate) fn new(doc: &ModelDocument) -> Result<Self> {
        Self::from_urdf(doc.urdf().context("kinematic execution requires URDF")?)
    }
    fn from_urdf(xml: &str) -> Result<Self> {
        let robot = urdf_rs::read_from_string(xml)?;
        let links: BTreeSet<_> = robot.links.iter().map(|link| link.name.as_str()).collect();
        ensure!(
            !links.is_empty() && links.len() == robot.links.len() && links.len() <= 1024,
            "invalid or oversized link tree"
        );
        let mut parents = BTreeMap::new();
        let mut joint_names = BTreeSet::new();
        let mut limits = Limits::new();
        for joint in &robot.joints {
            ensure!(
                links.contains(joint.parent.link.as_str())
                    && links.contains(joint.child.link.as_str())
                    && joint_names.insert(&joint.name)
                    && parents
                        .insert(joint.child.link.as_str(), joint.parent.link.as_str())
                        .is_none(),
                "invalid link or duplicate joint {}",
                joint.name
            );
            ensure!(
                joint.mimic.is_none(),
                "coupled joint {} requires a dedicated solver",
                joint.name
            );
            if joint.joint_type == JointType::Fixed {
                continue;
            }
            let (lower, upper) = match joint.joint_type {
                JointType::Continuous => (f64::NEG_INFINITY, f64::INFINITY),
                JointType::Revolute | JointType::Prismatic => {
                    (joint.limit.lower, joint.limit.upper)
                }
                _ => bail!("unsupported kinematic joint {}", joint.name),
            };
            ensure!(
                lower < upper
                    && joint.limit.velocity.is_finite()
                    && joint.limit.velocity > 0.
                    && joint.axis.xyz.0.iter().all(|v| v.is_finite())
                    && joint.axis.xyz.0.iter().map(|v| v * v).sum::<f64>() > 0.,
                "invalid axis or speed for {}",
                joint.name
            );
            limits.insert(joint.name.clone(), (lower, upper, joint.limit.velocity));
        }
        ensure!(
            parents.len() + 1 == links.len(),
            "kinematics requires a single rooted tree"
        );
        for &link in &links {
            let mut at = link;
            let mut depth = 0;
            while let Some(next) = parents.get(at) {
                depth += 1;
                ensure!(
                    depth < links.len() && depth <= 256,
                    "cyclic or excessively deep kinematic chain"
                );
                at = next;
            }
        }
        let chain = k::Chain::from(&robot);
        let names: Vec<_> = chain
            .iter_joints()
            .map(|joint| joint.name.clone())
            .collect();
        let home: Vec<_> = names
            .iter()
            .map(|id| {
                let (lo, hi, _) = limits[id];
                0_f64.clamp(lo, hi)
            })
            .collect();
        chain.set_joint_positions(&home)?;
        Ok(Self {
            chain,
            limits,
            names,
            tick: 0,
        })
    }
    pub(super) fn axes(&self) -> Limits {
        self.limits.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SLIDE: &str = r#"<robot name="s"><link name="base"/><link name="tool"/>
    <joint name="rail" type="prismatic"><parent link="base"/><child link="tool"/><axis xyz="0 0 1"/>
    <limit lower="0.1" upper="0.2" effort="1" velocity="0.5"/></joint></robot>"#;

    #[test]
    fn slide_respects_nonzero_home_travel_and_speed() -> Result<()> {
        let mut world = Kinematic::from_urdf(SLIDE)?;
        let invalid = BTreeMap::from([("rail".into(), 0.6)]);
        assert!(world.advance(1, &invalid).is_err());
        let first = world.advance(1, &Commands::new())?;
        assert_eq!(first.tick, 1);
        assert!((first.bodies["tool"].position[2] - 0.1).abs() < 1e-12);
        let closed = world.advance(1000, &BTreeMap::from([("rail".into(), 0.5)]))?;
        assert_eq!(closed.joints["rail"], 0.2);
        assert_eq!(closed.time_ns, 1001 * STEP_NS);
        Ok(())
    }

    #[test]
    fn invalid_urdf_trees_are_rejected_before_running() {
        assert!(
            Kinematic::from_urdf(&SLIDE.replace("child link=\"tool\"", "child link=\"other\""))
                .is_err()
        );
        assert!(
            Kinematic::from_urdf(&SLIDE.replace("child link=\"tool\"", "child link=\"base\""))
                .is_err()
        );
    }
}

impl PhysicsBackend for Kinematic {
    fn version(&self) -> &str {
        concat!("k ", env!("FACTORY_K_VERSION"))
    }
    fn checkpoint(&self) -> Result<PhysicsCheckpoint> {
        Ok(PhysicsCheckpoint::Kinematic {
            tick: self.tick,
            joints: self
                .names
                .iter()
                .cloned()
                .zip(self.chain.joint_positions())
                .collect(),
        })
    }
    fn restore(&mut self, saved: &PhysicsCheckpoint, velocities: &Commands) -> Result<State> {
        let PhysicsCheckpoint::Kinematic { tick, joints } = saved;
        ensure!(
            *tick <= u64::MAX / STEP_NS && joints.len() == self.names.len(),
            "invalid checkpoint tick or joint count"
        );
        self.validate_velocities(velocities)?;
        let positions = self
            .names
            .iter()
            .map(|name| -> Result<f64> {
                let value = *joints.get(name).context("joint missing from checkpoint")?;
                let (lo, hi, _) = self.limits[name];
                ensure!(
                    value.is_finite() && (lo..=hi).contains(&value),
                    "checkpoint joint {name} outside limits"
                );
                Ok(value)
            })
            .collect::<Result<Vec<_>>>()?;
        self.chain.set_joint_positions(&positions)?;
        self.tick = *tick;
        Ok(self.state(positions))
    }
    fn advance(&mut self, ticks: u32, velocities: &Commands) -> Result<State> {
        ensure!((1..=MAX_STEPS).contains(&ticks), "invalid step count");
        self.validate_velocities(velocities)?;
        let next_tick = self
            .tick
            .checked_add(u64::from(ticks))
            .filter(|t| *t <= u64::MAX / STEP_NS)
            .context("kinematic clock overflow")?;
        let mut q = self.chain.joint_positions();
        for (i, id) in self.names.iter().enumerate() {
            let (lo, hi, _) = self.limits[id];
            q[i] = (q[i]
                + velocities.get(id).copied().unwrap_or(0.)
                    * f64::from(ticks)
                    * STEP_NS as f64
                    * 1e-9)
                .clamp(lo, hi);
        }
        self.chain.set_joint_positions(&q)?;
        self.tick = next_tick;
        Ok(self.state(q))
    }
}

impl Kinematic {
    fn validate_velocities(&self, velocities: &Commands) -> Result<()> {
        for (id, v) in velocities {
            let (_, _, max) = self
                .limits
                .get(id)
                .with_context(|| format!("unknown joint {id}"))?;
            ensure!(
                v.is_finite() && v.abs() <= *max,
                "velocity exceeds the limit of {id}"
            );
        }
        Ok(())
    }

    fn state(&self, positions: Vec<f64>) -> State {
        State {
            tick: self.tick,
            time_ns: self.tick * STEP_NS,
            bodies: self.body_poses(),
            joints: self.names.iter().cloned().zip(positions).collect(),
            joint_velocities: Commands::new(),
            applied_servo_efforts: Commands::new(),
            cell: None,
        }
    }
}
impl Kinematic {
    #[cfg(feature = "studio")]
    pub(crate) fn preview_poses(
        &self,
        joints: &BTreeMap<String, f64>,
    ) -> Result<BTreeMap<String, BodyState>> {
        let q: Vec<_> = self
            .names
            .iter()
            .map(|id| {
                let (lo, hi, _) = self.limits[id];
                joints
                    .get(id)
                    .copied()
                    .unwrap_or_else(|| 0_f64.clamp(lo, hi))
            })
            .collect();
        ensure!(q.iter().all(|v| v.is_finite()), "invalid joint pose");
        self.chain.set_joint_positions_unchecked(&q);
        Ok(self.body_poses())
    }
    pub(super) fn body_poses(&self) -> BTreeMap<String, BodyState> {
        let transforms = self.chain.update_transforms();
        let mut bodies = BTreeMap::new();
        for (node, pose) in self.chain.iter().zip(transforms) {
            if let Some(link) = node.link().as_ref() {
                let t = pose.translation.vector;
                let r = pose.rotation.quaternion();
                bodies.insert(
                    link.name.clone(),
                    BodyState {
                        position: [t.x, t.y, t.z],
                        quaternion_xyzw: [r.i, r.j, r.k, r.w],
                    },
                );
            }
        }
        bodies
    }
}
