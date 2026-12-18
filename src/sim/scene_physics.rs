//! Physical operations of an educational production scene. World coordinates use metres, Y up.
//! Handles belong to one world and include a generation so slots can be reused safely.
use parry3d::{
    math::{Isometry, Point, Vector},
    shape::{Shape, SharedShape},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct BodyId(pub u32, pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct SurfaceId(pub u32, pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct JointId(pub u32, pub u32);

#[derive(Clone, Copy)]
pub(super) struct MovingSurface {
    pub body: BodyId,
    pub surface: SurfaceId,
}

#[derive(Clone, Copy)]
pub(super) enum ContactMaterial {
    Default,
    Friction(f32),
    MinimumFriction(f32),
    Moving(f32),
}

#[derive(Clone, Copy)]
pub(super) struct PositionMotor {
    pub stiffness: f32,
    pub damping: f32,
    pub max_force: f32,
}

pub(super) trait ScenePhysics: Send + Sync {
    fn fresh(&self) -> Box<dyn ScenePhysics>;
    fn step(&mut self);
    fn refresh_queries(&mut self);
    fn fixed_box(
        &mut self,
        size: [f32; 3],
        pose: Isometry<f32>,
        material: ContactMaterial,
    ) -> SurfaceId;
    fn moving_box(
        &mut self,
        size: [f32; 3],
        pose: Isometry<f32>,
        material: ContactMaterial,
    ) -> MovingSurface;
    fn kinematic_shape(&mut self, pose: Isometry<f32>, shape: SharedShape) -> BodyId;
    fn fixed_body(&mut self, pose: Isometry<f32>) -> BodyId;
    fn dynamic_body(
        &mut self,
        pose: Isometry<f32>,
        shape: SharedShape,
        mass: f32,
        friction: f32,
    ) -> (BodyId, SurfaceId);
    fn remove_body(&mut self, body: BodyId);
    /// The axis is a unit vector in the coincident local frames of both bodies.
    fn linear_joint(
        &mut self,
        base: BodyId,
        carriage: BodyId,
        axis: Vector<f32>,
        limits: [f32; 2],
        motor: Option<PositionMotor>,
    ) -> JointId;
    fn set_motor_target(&mut self, joint: JointId, target: f32);
    fn body_pose(&self, body: BodyId) -> Isometry<f32>;
    fn body_velocity(&self, body: BodyId) -> Vector<f32>;
    fn wake(&mut self, body: BodyId);
    fn apply_impulse(&mut self, body: BodyId, impulse: Vector<f32>);
    fn stop_at(&mut self, body: BodyId, target: Isometry<f32>);
    fn set_pose(&mut self, body: BodyId, target: Isometry<f32>);
    fn move_kinematic(&mut self, body: BodyId, target: Isometry<f32>);
    fn commanded_pose(&self, body: BodyId) -> Isometry<f32>;
    fn set_carried(&mut self, body: BodyId, surface: SurfaceId, carried: bool);
    fn shape(&self, surface: SurfaceId) -> &dyn Shape;
    fn set_shape(&mut self, surface: SurfaceId, shape: SharedShape);
    fn set_mass(&mut self, surface: SurfaceId, mass: f32);
    fn mass(&self, surface: SurfaceId) -> f32;
    fn surface_velocity(&self, surface: SurfaceId) -> Vector<f32>;
    fn set_surface_velocity(&mut self, surface: SurfaceId, velocity: Vector<f32>) -> Vector<f32>;
    fn hits_fixture(&self, pose: &Isometry<f32>, shape: &dyn Shape) -> bool;
    fn ray_hit(
        &self,
        origin: Point<f32>,
        unit_direction: Vector<f32>,
        range: f32,
        accepts: &dyn Fn(SurfaceId) -> bool,
    ) -> Option<(SurfaceId, f32)>;
    fn mass_in_contact(&self, surface: SurfaceId, load: SurfaceId) -> Option<f32>;
}
