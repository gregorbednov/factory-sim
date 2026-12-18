//! Portable checkpoints for programs whose participants expose all their state.
use super::*;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Checkpoint {
    schema_version: u32,
    factory_version: String,
    model_sha256: String,
    program_sha256: String,
    physics_version: String,
    physics: backend::PhysicsCheckpoint,
    velocities: Commands,
    completed_steps: Vec<u64>,
}

impl Runner {
    fn check_checkpoint_participants(&self) -> Result<()> {
        ensure!(
            self.execution.external.is_none(),
            "external robot controller does not expose checkpoints"
        );
        ensure!(
            !self.program.controllers.iter().any(|plc| plc.active),
            "active equipment controller does not expose checkpoints"
        );
        ensure!(
            self.program.cell.is_none(),
            "dynamic tool and workcell do not expose checkpoints"
        );
        Ok(())
    }

    pub(super) fn checkpoint(&self) -> Result<Checkpoint> {
        self.check_checkpoint_participants()?;
        Ok(Checkpoint {
            schema_version: 1,
            factory_version: env!("CARGO_PKG_VERSION").into(),
            model_sha256: self.model_sha256.clone(),
            program_sha256: self.program_sha256.clone(),
            physics_version: self.world.version().into(),
            physics: self.world.checkpoint()?,
            velocities: self.execution.velocities.clone(),
            completed_steps: self.execution.transitions.clone(),
        })
    }

    pub(super) fn restore_checkpoint(&mut self, saved: Checkpoint) -> Result<()> {
        self.check_checkpoint_participants()?;
        ensure!(
            saved.schema_version == 1
                && saved.factory_version == env!("CARGO_PKG_VERSION")
                && self.model_sha256 == saved.model_sha256
                && self.program_sha256 == saved.program_sha256
                && self.world.version() == saved.physics_version,
            "checkpoint does not match this program, model or runtime"
        );
        let tick = saved.physics.tick();
        let period = u64::from(self.program.period_ticks);
        let entered = saved.completed_steps.last().copied().unwrap_or(0);
        ensure!(
            tick <= u64::from(self.program.horizon_ticks)
                && entered <= tick
                && saved.completed_steps.len() <= self.program.steps.len()
                && saved
                    .completed_steps
                    .iter()
                    .all(|t| *t > 0 && t % period == 0)
                && saved
                    .completed_steps
                    .windows(2)
                    .all(|pair| pair[0] < pair[1]),
            "invalid checkpoint program history"
        );
        ensure!(
            saved.velocities.keys().eq(self.execution.velocities.keys()),
            "checkpoint drive set differs"
        );
        let mut image = Image {
            tick: 0,
            values: self
                .program
                .signals
                .iter()
                .map(|(id, s)| (id.clone(), s.initial))
                .collect(),
            changes: Vec::new(),
            errors: Vec::new(),
        };
        // With on-board instructions as the only writer, completed instruction times determine the signal history.
        for (instruction, &when) in self.program.steps.iter().zip(&saved.completed_steps) {
            let previous = image.tick;
            image.tick = when;
            match instruction {
                Step::SetSignal { tag, value } => image.set(tag, *value)?,
                Step::WaitSignal { tag, value } => ensure!(
                    image.read_named(tag)? == *value,
                    "checkpoint completed an unsatisfied signal wait"
                ),
                Step::WaitTicks { ticks } => ensure!(
                    when - previous >= u64::from(*ticks),
                    "checkpoint completed a wait early"
                ),
                _ => {}
            }
        }
        ensure!(
            saved.completed_steps.len() < self.program.steps.len() || tick == entered,
            "checkpoint clock exceeds program completion"
        );
        image.tick = tick;
        // Validate all program data before restoring the physical world.
        let state = self.world.restore(&saved.physics, &saved.velocities)?;
        let execution = &mut self.execution;
        execution.image = image;
        execution.velocities = saved.velocities;
        execution.index = saved.completed_steps.len();
        execution.entered = entered;
        execution.transitions = saved.completed_steps;
        self.state = (tick != 0).then_some(state);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value as Json, json};

    fn abb() -> Result<ModelDocument> {
        ModelDocument::read(
            &Path::new(env!("FACTORY_SOURCE_ROOT"))
                .join("equipment/industrial/abb-irb120-3-58-1.0.0.equipment.factory"),
        )
    }
    fn motion() -> Json {
        json!({"schema_version":1,"period_ticks":5,"horizon_ticks":2000,
            "signals":{"ready":{"direction":"sensor","initial":false}},
            "steps":[{"op":"set_signal","tag":"ready","value":true},
               {"op":"move_joints","positions":{"joint_1":0.2},"speed":0.5,"acceleration":2.0,"tolerance":0.001},
               {"op":"wait_signal","tag":"ready","value":true},{"op":"wait_ticks","ticks":15}]})
    }
    #[test]
    fn partial_kinematic_motion_restores_in_a_fresh_runner() -> Result<()> {
        let model = abb()?;
        let program = motion();
        let mut reference = Runner::new(&model, Kind::Kinematic, &program)?;
        let at_zero = reference.snapshot();
        let initial = serde_json::to_value(reference.checkpoint()?)?;
        reference.step(83)?;
        let midpoint = reference.snapshot();
        let bytes = serde_json::to_vec(&reference.checkpoint()?)?;
        reference.step(1000)?;
        let final_report = serde_json::to_value(reference.report()?)?;
        assert_eq!(final_report["completed"], true);
        let mut resumed = Runner::new(&model, Kind::Kinematic, &program)?;
        resumed.restore_checkpoint(serde_json::from_slice(&bytes)?)?;
        assert_eq!(resumed.snapshot(), midpoint);
        for key in ["program", "joints", "history"] {
            let mut corrupt: Json = serde_json::from_slice(&bytes)?;
            match key {
                "program" => corrupt["program_sha256"] = json!("other"),
                "joints" => corrupt["physics"]["joints"]["joint_1"] = json!(1e24),
                _ => corrupt["completed_steps"] = json!([500]),
            }
            assert!(
                resumed
                    .restore_checkpoint(serde_json::from_value(corrupt)?)
                    .is_err()
            );
            assert_eq!(resumed.snapshot(), midpoint);
        }
        resumed.step(1000)?;
        assert_eq!(serde_json::to_value(resumed.report()?)?, final_report);
        let mut at_home = Runner::new(&model, Kind::Kinematic, &program)?;
        at_home.step(25)?;
        at_home.restore_checkpoint(serde_json::from_value(initial)?)?;
        assert_eq!(at_home.snapshot(), at_zero);
        Ok(())
    }

    #[test]
    fn checkpoints_require_every_active_participant() -> Result<()> {
        let mut definition = motion();
        definition["controllers"] =
            json!([{"id":"local","backend":"mock","program":"{}","period_ticks":5,"bindings":[]}]);
        let runner = Runner::new(&abb()?, Kind::Kinematic, &definition)?;
        assert!(
            runner
                .checkpoint()
                .err()
                .unwrap()
                .to_string()
                .contains("equipment controller")
        );
        Ok(())
    }
}
