//! FMI 2 Co-Simulation runs in a separate, explicitly authorized Linux process.
use super::state_machine::{numeric, typed};
use super::*;
use crate::worker::Worker;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::{io::Write, path::PathBuf, process::Command};

pub(super) struct Fmu;
struct Instance {
    worker: Worker,
    ports: Vec<Binding>,
}
impl Backend for Fmu {
    fn id(&self) -> &'static str {
        "fmi2_cs"
    }
    fn version(&self) -> &'static str {
        "FMI 2.0 Co-Simulation / Factory ABI 1"
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            virtual_time: true,
            time: TimeCapabilities::simulated(),
            ..Default::default()
        }
    }
    fn create(&self, cfg: &Config) -> Result<Box<dyn SoftPlc>> {
        self.create_at_hz(cfg, crate::sim::HZ)
    }
    fn create_at_hz(&self, cfg: &Config, hz: u32) -> Result<Box<dyn SoftPlc>> {
        ensure!(
            hz > 0 && cfg.tasks.is_empty() && cfg.libraries.is_empty(),
            "FMU expects one externally clocked task"
        );
        ensure!(
            cfg.program.len() <= 44 * 1024 * 1024,
            "FMU exceeds archive limit"
        );
        let bytes = STANDARD
            .decode(cfg.program.trim())
            .context("expected a base64-encoded FMU archive")?;
        ensure!(bytes.len() <= 32 * 1024 * 1024, "FMU exceeds archive limit");
        let digest = format!("{:x}", Sha256::digest(&bytes));
        let grants = std::env::var("FACTORY_TRUSTED_FMU_SHA256").unwrap_or_default();
        ensure!(
            grants
                .split(',')
                .any(|s| s.trim().eq_ignore_ascii_case(&digest)),
            "clocked execution of FMU {digest} requires approval in FACTORY_TRUSTED_FMU_SHA256"
        );
        let runtime = PathBuf::from(
            std::env::var_os("FACTORY_FMU_VENV")
                .context("set FACTORY_FMU_VENV to a Python environment with FMPy")?,
        )
        .canonicalize()?;
        ensure!(
            runtime.join("pyvenv.cfg").is_file() && runtime.join("bin/python").is_file(),
            "invalid FMPy environment"
        );
        let mut archive = tempfile::NamedTempFile::new()?;
        archive.write_all(&bytes)?;
        archive.flush()?;
        let mut cmd = Command::new("bwrap");
        cmd.args([
            "--unshare-all",
            "--die-with-parent",
            "--new-session",
            "--clearenv",
            "--cap-drop",
            "ALL",
        ]);
        for path in ["/nix/store", "/usr", "/bin", "/lib", "/lib64"] {
            cmd.args(["--ro-bind-try", path, path]);
        }
        cmd.arg("--ro-bind").arg(runtime).arg("/runtime");
        cmd.arg("--ro-bind").arg(archive.path()).arg("/model.fmu");
        cmd.args([
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--tmpfs",
            "/tmp",
            "--chdir",
            "/tmp",
            "--setenv",
            "HOME",
            "/tmp",
            "--setenv",
            "OPENBLAS_NUM_THREADS",
            "1",
        ]);
        if let Some(libs) = std::env::var_os("FACTORY_FMU_LIBRARY_PATH") {
            cmd.args(["--setenv", "LD_LIBRARY_PATH"]).arg(libs);
        }
        cmd.args([
            "--",
            "/runtime/bin/python",
            "-I",
            "-u",
            "-c",
            include_str!("../../adapters/fmi/worker.py"),
        ]);
        let mut worker = Worker::start("FMI 2 Co-Simulation", &mut cmd)?;
        let ready=worker.request(serde_json::json!({"hz":hz,"period":cfg.period_ticks,"ports":cfg.bindings,"initial":cfg.initial}))?;
        ensure!(ready["ready"] == true, "FMU failed to initialize");
        Ok(Box::new(Instance {
            worker,
            ports: cfg.bindings.clone(),
        }))
    }
}
impl SoftPlc for Instance {
    fn ports(&self) -> &[Binding] {
        &self.ports
    }
    fn scan(&mut self, tick: u64, inputs: &[(usize, Value)]) -> Result<Vec<(usize, Value)>> {
        let inputs: BTreeMap<_, _> = inputs
            .iter()
            .map(|(i, v)| (&self.ports[*i].signal, numeric(*v)))
            .collect();
        let reply = self
            .worker
            .request(serde_json::json!({"tick":tick,"inputs":inputs}))?;
        self.ports
            .iter()
            .enumerate()
            .filter(|(_, p)| p.direction == Direction::Actuator)
            .map(|(i, p)| {
                let v = reply["outputs"][&p.signal]
                    .as_f64()
                    .context("missing numeric FMU output")?;
                Ok((i, typed(v, p.value_type)?))
            })
            .collect()
    }
}
