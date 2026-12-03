//! Clock-neutral commands against a single imported-model world. All coordinates use SI.
use super::*;
use crate::sim::scene_physics::ScenePhysics;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum WorldCommand {
    SpawnBox {
        id: String,
        center_m: [f32; 3],
        size_m: [f32; 3],
        mass_kg: f32,
        friction: f32,
    },
    RemoveBody {
        id: String,
    },
    SetForce {
        id: String,
        force_n: [f32; 3],
    },
    ApplyImpulse {
        id: String,
        impulse_ns: [f32; 3],
    },
    BodyVelocity {
        id: String,
    },
    Ray {
        origin_m: [f32; 3],
        direction: [f32; 3],
        max_distance_m: f32,
    },
    Contacts,
}

impl Native {
    fn named_body(&self, id: &str) -> Result<RigidBodyHandle> {
        self.bodies
            .get(id)
            .copied()
            .with_context(|| format!("unknown body {id}"))
    }
    fn collider_name(&self, handle: ColliderHandle) -> Option<&str> {
        let parent = self.world.colliders.get(handle)?.parent()?;
        self.bodies
            .iter()
            .find_map(|(id, body)| (*body == parent).then_some(id.as_str()))
    }
    pub(super) fn command(&mut self, request: WorldCommand) -> Result<Value> {
        use WorldCommand::*;
        match request {
            SpawnBox {
                id,
                center_m,
                size_m,
                mass_kg,
                friction,
            } => {
                ensure!(
                    !id.trim().is_empty()
                        && id.len() <= 128
                        && !self.bodies.contains_key(&id)
                        && self.bodies.len() < 4096,
                    "invalid or duplicate body ID or full world"
                );
                ensure!(
                    center_m.iter().all(|v| v.is_finite())
                        && size_m.iter().all(|v| v.is_finite() && *v > 0.)
                        && mass_kg.is_finite()
                        && mass_kg > 0.
                        && friction.is_finite()
                        && friction >= 0.,
                    "invalid box parameters"
                );
                let [x, y, z] = size_m.map(|v| v / 2.);
                let shape = ColliderBuilder::cuboid(x, y, z)
                    .mass(mass_kg)
                    .friction(friction);
                let body = self
                    .world
                    .bodies
                    .insert(RigidBodyBuilder::dynamic().translation(center_m.into()));
                self.world
                    .colliders
                    .insert_with_parent(shape, body, &mut self.world.bodies);
                self.bodies.insert(id, body);
            }
            RemoveBody { id } => {
                let handle = self.named_body(&id)?;
                let w = &mut self.world;
                w.bodies.remove(
                    handle,
                    &mut w.islands,
                    &mut w.colliders,
                    &mut w.joints,
                    &mut w.multibody,
                    true,
                );
                self.bodies.remove(&id);
            }
            SetForce { id, force_n } => {
                ensure!(force_n.iter().all(|v| v.is_finite()), "invalid force");
                let handle = self.named_body(&id)?;
                let body = &mut self.world.bodies[handle];
                ensure!(body.is_dynamic(), "force requires a dynamic body");
                body.reset_forces(true);
                body.add_force(force_n.into(), true);
            }
            ApplyImpulse { id, impulse_ns } => {
                ensure!(impulse_ns.iter().all(|v| v.is_finite()), "invalid impulse");
                let handle = self.named_body(&id)?;
                let body = &mut self.world.bodies[handle];
                ensure!(body.is_dynamic(), "impulse requires a dynamic body");
                body.apply_impulse(impulse_ns.into(), true);
            }
            BodyVelocity { id } => {
                let body = &self.world.bodies[self.named_body(&id)?];
                let linear: [f32; 3] = (*body.linvel()).into();
                let angular: [f32; 3] = (*body.angvel()).into();
                return Ok(json!({"linear_m_s":linear,"angular_rad_s":angular}));
            }
            Ray {
                origin_m,
                direction,
                max_distance_m,
            } => {
                ensure!(
                    origin_m.iter().chain(&direction).all(|v| v.is_finite())
                        && max_distance_m.is_finite()
                        && max_distance_m > 0.,
                    "invalid ray"
                );
                let unit = Vector::from(direction)
                    .try_normalize(1e-10)
                    .context("zero ray direction")?;
                self.world.queries.update(&self.world.colliders);
                let hit = self
                    .world
                    .ray_hit(origin_m.into(), unit, max_distance_m, &|_| true);
                return Ok(hit.map_or(Value::Null,|(collider,dist)|json!({"body":self.collider_name(collider.into()),"distance_m":dist})));
            }
            Contacts => {
                let mut contacts = BTreeSet::new();
                for pair in self
                    .world
                    .narrow
                    .contact_pairs()
                    .filter(|p| p.has_any_active_contact)
                {
                    if let (Some(a), Some(b)) = (
                        self.collider_name(pair.collider1),
                        self.collider_name(pair.collider2),
                    ) {
                        contacts.insert(if a < b { (a, b) } else { (b, a) });
                    }
                }
                return Ok(json!(contacts));
            }
        }
        Ok(Value::Null)
    }
}
