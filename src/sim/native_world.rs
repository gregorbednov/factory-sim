//! Rapier implementation shared by the legacy scene and the native SDF executor.
use super::{DT, scene_physics::*};
use rapier3d::prelude::*;
use std::collections::HashMap;
#[derive(Default)]
struct Surfaces {
    velocities: HashMap<ColliderHandle, Vector<Real>>,
}

impl PhysicsHooks for Surfaces {
    fn modify_solver_contacts(&self, ctx: &mut ContactModificationContext<'_>) {
        let first = self
            .velocities
            .get(&ctx.collider1)
            .copied()
            .unwrap_or_default();
        let second = self
            .velocities
            .get(&ctx.collider2)
            .copied()
            .unwrap_or_default();
        let relative_velocity = first - second;
        for contact in &mut *ctx.solver_contacts {
            contact.tangent_velocity = relative_velocity;
        }
    }
}

pub(super) struct World {
    surfaces: Surfaces,
    pipeline: PhysicsPipeline,
    parameters: IntegrationParameters,
    pub(super) islands: IslandManager,
    broad: BroadPhaseMultiSap,
    pub(super) narrow: NarrowPhase,
    pub(super) bodies: RigidBodySet,
    pub(super) colliders: ColliderSet,
    pub(super) joints: ImpulseJointSet,
    pub(super) multibody: MultibodyJointSet,
    ccd: CCDSolver,
    pub(super) queries: QueryPipeline,
}

impl World {
    pub(super) fn new() -> Self {
        let mut world = Self::empty(DT);
        world.colliders.insert(
            ColliderBuilder::cuboid(1000.0, 0.15, 1000.0).translation(vector![0.0, -0.15, 0.0]),
        );
        world
    }

    pub(super) fn empty(dt: f32) -> Self {
        Self {
            surfaces: Surfaces::default(),
            pipeline: PhysicsPipeline::new(),
            parameters: IntegrationParameters {
                dt,
                ..Default::default()
            },
            islands: IslandManager::new(),
            broad: BroadPhaseMultiSap::new(),
            narrow: NarrowPhase::new(),
            bodies: RigidBodySet::new(),
            colliders: ColliderSet::new(),
            joints: ImpulseJointSet::new(),
            multibody: MultibodyJointSet::new(),
            ccd: CCDSolver::new(),
            queries: QueryPipeline::new(),
        }
    }

    pub(super) fn advance(&mut self, gravity: &Vector<Real>) {
        self.pipeline.step(
            gravity,
            &self.parameters,
            &mut self.islands,
            &mut self.broad,
            &mut self.narrow,
            &mut self.bodies,
            &mut self.colliders,
            &mut self.joints,
            &mut self.multibody,
            &mut self.ccd,
            Some(&mut self.queries),
            &self.surfaces,
            &(),
        );
    }
}

// Handles retain both Rapier arena components without exposing the engine to the scene.
macro_rules! scene_handle {
    ($scene:ident, $native:ident) => {
        impl From<$native> for $scene {
            fn from(handle: $native) -> Self {
                let (index, generation) = handle.into_raw_parts();
                Self(index, generation)
            }
        }
        impl From<$scene> for $native {
            fn from(handle: $scene) -> Self {
                Self::from_raw_parts(handle.0, handle.1)
            }
        }
    };
}
scene_handle!(BodyId, RigidBodyHandle);
scene_handle!(SurfaceId, ColliderHandle);
scene_handle!(JointId, ImpulseJointHandle);

fn box_collider([x, y, z]: [f32; 3], material: ContactMaterial) -> ColliderBuilder {
    let shape = ColliderBuilder::cuboid(x * 0.5, y * 0.5, z * 0.5);
    match material {
        ContactMaterial::Default => shape.friction(super::DEFAULT_SURFACE_FRICTION),
        ContactMaterial::Friction(f) => shape.friction(f),
        ContactMaterial::MinimumFriction(f) => shape
            .friction(f)
            .friction_combine_rule(CoefficientCombineRule::Min),
        ContactMaterial::Moving(f) => shape
            .friction(f)
            .active_hooks(ActiveHooks::MODIFY_SOLVER_CONTACTS),
    }
}
impl ScenePhysics for World {
    fn fresh(&self) -> Box<dyn ScenePhysics> {
        Box::new(Self::new())
    }
    fn step(&mut self) {
        self.advance(&vector![0., -10., 0.])
    }
    fn refresh_queries(&mut self) {
        self.queries.update(&self.colliders)
    }
    fn fixed_box(
        &mut self,
        size: [f32; 3],
        pose: Isometry<Real>,
        material: ContactMaterial,
    ) -> SurfaceId {
        self.colliders
            .insert(box_collider(size, material).position(pose))
            .into()
    }
    fn moving_box(
        &mut self,
        size: [f32; 3],
        pose: Isometry<Real>,
        material: ContactMaterial,
    ) -> MovingSurface {
        let body = self
            .bodies
            .insert(RigidBodyBuilder::kinematic_position_based().position(pose));
        let surface =
            self.colliders
                .insert_with_parent(box_collider(size, material), body, &mut self.bodies);
        MovingSurface {
            body: body.into(),
            surface: surface.into(),
        }
    }
    fn kinematic_shape(&mut self, pose: Isometry<Real>, shape: SharedShape) -> BodyId {
        let body = self
            .bodies
            .insert(RigidBodyBuilder::kinematic_position_based().position(pose));
        self.colliders
            .insert_with_parent(ColliderBuilder::new(shape), body, &mut self.bodies);
        body.into()
    }
    fn fixed_body(&mut self, pose: Isometry<Real>) -> BodyId {
        self.bodies
            .insert(RigidBodyBuilder::fixed().position(pose))
            .into()
    }
    fn dynamic_body(
        &mut self,
        pose: Isometry<Real>,
        shape: SharedShape,
        mass: f32,
        friction: f32,
    ) -> (BodyId, SurfaceId) {
        let body = self
            .bodies
            .insert(RigidBodyBuilder::dynamic().position(pose).ccd_enabled(true));
        let collider = ColliderBuilder::new(shape).mass(mass).friction(friction);
        let surface = self
            .colliders
            .insert_with_parent(collider, body, &mut self.bodies);
        (body.into(), surface.into())
    }
    fn remove_body(&mut self, body: BodyId) {
        let body = RigidBodyHandle::from(body);
        for surface in self.bodies[body].colliders() {
            self.surfaces.velocities.remove(surface);
        }
        self.bodies.remove(
            body,
            &mut self.islands,
            &mut self.colliders,
            &mut self.joints,
            &mut self.multibody,
            true,
        );
    }
    fn linear_joint(
        &mut self,
        base: BodyId,
        carriage: BodyId,
        axis: Vector<Real>,
        limits: [f32; 2],
        motor: Option<PositionMotor>,
    ) -> JointId {
        let mut slider =
            PrismaticJointBuilder::new(nalgebra::Unit::new_unchecked(axis)).limits(limits);
        if let Some(m) = motor {
            slider = slider
                .motor_position(0., m.stiffness, m.damping)
                .motor_max_force(m.max_force);
        }
        self.joints
            .insert(base.into(), carriage.into(), slider, true)
            .into()
    }
    fn set_motor_target(&mut self, joint: JointId, target: f32) {
        let joint = self
            .joints
            .get_mut(joint.into(), true)
            .expect("live slider");
        let axis = JointAxis::LinX;
        let motor = joint.data.motor(axis).expect("slider has a position motor");
        let (stiffness, damping) = (motor.stiffness, motor.damping);
        joint
            .data
            .set_motor_position(axis, target, stiffness, damping);
    }
    fn body_pose(&self, body: BodyId) -> Isometry<Real> {
        *self.bodies[RigidBodyHandle::from(body)].position()
    }
    fn body_velocity(&self, body: BodyId) -> Vector<Real> {
        *self.bodies[RigidBodyHandle::from(body)].linvel()
    }
    fn wake(&mut self, body: BodyId) {
        self.bodies[RigidBodyHandle::from(body)].wake_up(true)
    }
    fn apply_impulse(&mut self, body: BodyId, impulse: Vector<Real>) {
        self.bodies[RigidBodyHandle::from(body)].apply_impulse(impulse, true)
    }
    fn stop_at(&mut self, body: BodyId, target: Isometry<Real>) {
        let body = &mut self.bodies[RigidBodyHandle::from(body)];
        body.set_position(target, true);
        body.set_linvel(Vector::zeros(), true);
        body.set_angvel(Vector::zeros(), true);
    }
    fn set_pose(&mut self, body: BodyId, target: Isometry<Real>) {
        self.bodies[RigidBodyHandle::from(body)].set_position(target, true)
    }
    fn move_kinematic(&mut self, body: BodyId, target: Isometry<Real>) {
        self.bodies[RigidBodyHandle::from(body)].set_next_kinematic_position(target)
    }
    fn commanded_pose(&self, body: BodyId) -> Isometry<Real> {
        *self.bodies[RigidBodyHandle::from(body)].next_position()
    }
    fn set_carried(&mut self, body: BodyId, surface: SurfaceId, carried: bool) {
        self.colliders[ColliderHandle::from(surface)].set_enabled(!carried);
        let body = &mut self.bodies[RigidBodyHandle::from(body)];
        body.set_body_type(
            if carried {
                RigidBodyType::KinematicPositionBased
            } else {
                RigidBodyType::Dynamic
            },
            true,
        );
        body.set_linvel(Vector::zeros(), true);
        body.set_angvel(Vector::zeros(), true);
        if carried {
            body.set_next_kinematic_position(*body.position());
        }
    }
    fn shape(&self, surface: SurfaceId) -> &dyn Shape {
        self.colliders[ColliderHandle::from(surface)].shape()
    }
    fn set_shape(&mut self, surface: SurfaceId, shape: SharedShape) {
        self.colliders[ColliderHandle::from(surface)].set_shape(shape)
    }
    fn set_mass(&mut self, surface: SurfaceId, mass: f32) {
        self.colliders[ColliderHandle::from(surface)].set_mass(mass)
    }
    fn mass(&self, surface: SurfaceId) -> f32 {
        self.colliders[ColliderHandle::from(surface)].mass()
    }
    fn surface_velocity(&self, surface: SurfaceId) -> Vector<Real> {
        self.surfaces
            .velocities
            .get(&surface.into())
            .copied()
            .unwrap_or_default()
    }
    fn set_surface_velocity(&mut self, surface: SurfaceId, velocity: Vector<Real>) -> Vector<Real> {
        self.surfaces
            .velocities
            .insert(surface.into(), velocity)
            .unwrap_or_default()
    }
    fn hits_fixture(&self, pose: &Isometry<Real>, shape: &dyn Shape) -> bool {
        self.queries
            .intersection_with_shape(
                &self.bodies,
                &self.colliders,
                pose,
                shape,
                QueryFilter::exclude_dynamic(),
            )
            .is_some()
    }
    fn ray_hit(
        &self,
        origin: Point<Real>,
        unit_direction: Vector<Real>,
        range: f32,
        accepts: &dyn Fn(SurfaceId) -> bool,
    ) -> Option<(SurfaceId, f32)> {
        self.queries
            .cast_ray(
                &self.bodies,
                &self.colliders,
                &Ray::new(origin, unit_direction),
                range,
                true,
                QueryFilter::default().predicate(&|h, _| accepts(h.into())),
            )
            .map(|(h, d)| (h.into(), d))
    }
    fn mass_in_contact(&self, surface: SurfaceId, load: SurfaceId) -> Option<f32> {
        self.narrow
            .contact_pair(surface.into(), load.into())
            .filter(|p| p.has_any_active_contact)
            .map(|_| self.mass(load))
    }
}
