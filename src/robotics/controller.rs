use super::*;
use crate::worker::Worker;
use std::{fs, path::PathBuf, process::Command};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Selection {
    pub id: String,
    #[serde(default)]
    pub options: serde_json::Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Installed {
    executable: PathBuf,
    #[serde(default)]
    args: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Manual,
    Realtime,
    Accelerated,
    Series,
}

impl Mode {
    pub(super) fn check(self, id: &str, declared: &softplc::TimeCapabilities) -> Result<()> {
        let clocked = declared.external_clock;
        match self {
            Self::Realtime => ensure!(
                clocked || declared.realtime_io,
                "controller {id} has no compatible real-time interface"
            ),
            Self::Manual => ensure!(
                clocked && declared.reset_by_recreation,
                "manual stepping requires external clock and reset support from {id}"
            ),
            Self::Accelerated | Self::Series => {
                ensure!(
                    clocked && declared.accelerated,
                    "controller {id} does not support accelerated execution"
                );
                if self == Self::Series {
                    ensure!(
                        declared.independent_instances && declared.reset_by_recreation,
                        "series requires independent, resettable instances of {id}"
                    );
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wall_clock_and_single_instance_modes_are_checked_independently() {
        let live = softplc::TimeCapabilities {
            realtime_io: true,
            ..Default::default()
        };
        assert!(Mode::Realtime.check("device", &live).is_ok());
        for mode in [Mode::Manual, Mode::Accelerated, Mode::Series] {
            assert!(mode.check("device", &live).is_err());
        }
        let single = softplc::TimeCapabilities {
            external_clock: true,
            accelerated: true,
            reset_by_recreation: true,
            ..Default::default()
        };
        assert!(Mode::Accelerated.check("single", &single).is_ok());
        assert!(Mode::Manual.check("single", &single).is_ok());
        assert!(Mode::Series.check("single", &single).is_err());
    }
}

pub(super) struct External {
    worker: Worker,
    pub version: String,
}
impl External {
    pub fn open(
        selection: &Selection,
        period: u32,
        step_ns: u64,
        axes: &Commands,
        mode: Mode,
        seed: u64,
        doc: &ModelDocument,
    ) -> Result<Self> {
        let mut command = if selection.id == "ruckig" {
            let interpreter =
                std::env::var_os("FACTORY_ROBOT_PYTHON").unwrap_or_else(|| "python3".into());
            let mut c = Command::new(interpreter);
            c.args([
                "-u",
                "-c",
                include_str!("../../adapters/robotics/ruckig_controller.py"),
            ]);
            c
        } else {
            let registry = std::env::var_os("FACTORY_ROBOT_CONTROLLERS")
                .context("select a local controller registry with FACTORY_ROBOT_CONTROLLERS")?;
            let installed: BTreeMap<String, Installed> =
                serde_json::from_slice(&fs::read(registry)?)?;
            let entry = installed
                .get(&selection.id)
                .context("controller has no local execution permission")?;
            ensure!(
                entry.executable.is_absolute(),
                "installed controller executable must have an absolute path"
            );
            let mut c = Command::new(&entry.executable);
            c.args(&entry.args);
            c
        };
        // Planners may require the link tree and limits. Strip external geometry
        // references before handing the URDF to a third-party parser.
        let planning_urdf = doc
            .urdf()
            .map(|source| -> Result<String> {
                let mut robot = urdf_rs::read_from_string(source)?;
                for link in &mut robot.links {
                    link.visual.clear();
                    link.collision.clear();
                }
                robot.materials.clear();
                Ok(urdf_rs::write_to_string(&robot)?)
            })
            .transpose()?;
        let mut worker = Worker::start(&selection.id, &mut command)?;
        let info = worker.request(
            serde_json::json!({"op":"initialize","abi":1,"seed":seed,"step_ns":step_ns,"period_ticks":period,
            "axes":axes.keys().collect::<Vec<_>>(),"model_urdf":planning_urdf,"options":selection.options}),
        )?;
        let timing = serde_json::from_value(info["capabilities"].clone())
            .context("invalid robot controller time capabilities")?;
        mode.check(&selection.id, &timing)?;
        ensure!(info["abi"] == 1, "incompatible robot controller ABI");
        let version = info["version"]
            .as_str()
            .filter(|s| !s.is_empty())
            .context("missing controller version")?
            .to_owned();
        Ok(Self { worker, version })
    }
    pub fn drive(
        &mut self,
        step: usize,
        state: &State,
        current: &mut Commands,
        targets: &Commands,
        speed: f64,
        acceleration: f64,
        tolerance: f64,
        dt: f64,
    ) -> Result<bool> {
        let reply=self.worker.request(serde_json::json!({"op":"drive","step":step,"tick":state.tick,"positions":state.joints,
            "velocities":current,"targets":targets,"speed":speed,"acceleration":acceleration,"tolerance":tolerance}))?;
        let next: Commands = serde_json::from_value(reply["velocities"].clone())?;
        ensure!(
            next.keys().eq(targets.keys()),
            "controller returned a different axis set"
        );
        let mut reached = true;
        for (name, value) in &next {
            let prev = current.get(name).context("unknown command axis")?;
            ensure!(
                value.is_finite()
                    && value.abs() <= speed + 1e-9
                    && (value - prev).abs() <= acceleration * dt + 1e-8,
                "controller exceeded {name} speed or acceleration"
            );
            reached &= (state.joints.get(name).context("missing joint state")? - targets[name])
                .abs()
                <= tolerance
                && value.abs() <= 1e-8;
        }
        current.extend(next);
        Ok(reached)
    }
}
