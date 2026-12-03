//! Original Gazebo VelocityControl system, enabled by a local, content-pinned grant.
use super::*;
use sha2::{Digest, Sha256};
use std::{ffi::OsStr, fs, path::PathBuf};

const CLASS: &str = "gz::sim::systems::VelocityControl";
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    library: PathBuf,
    sha256: String,
}
pub(super) struct System {
    attribute: std::ops::Range<usize>,
    grant: Grant,
}
impl System {
    pub(super) fn inspect(doc: &ModelDocument, model: Node<'_, '_>) -> Result<Option<Self>> {
        let mut plugins = model.descendants().filter(|n| n.has_tag_name("plugin"));
        let Some(plugin) = plugins.next() else {
            return Ok(None);
        };
        ensure!(
            cfg!(target_os = "linux"),
            "isolated Gazebo systems require Linux"
        );
        ensure!(
            plugins.next().is_none()
                && plugin.parent_element() == Some(model)
                && plugin.attribute("name") == Some(CLASS),
            "supported original model system: one Gazebo VelocityControl"
        );
        let filename = plugin
            .attribute_node("filename")
            .context("missing Gazebo system filename")?;
        ensure!(
            filename.value() == "gz-sim-velocity-control-system",
            "unsupported Gazebo system filename"
        );
        let mut seen = BTreeSet::new();
        for p in plugin.children().filter(|n| n.is_element()) {
            ensure!(
                matches!(p.tag_name().name(), "initial_linear" | "initial_angular")
                    && seen.insert(p.tag_name().name())
                    && p.attributes().len() == 0
                    && p.children().all(|n| n.is_text()),
                "unsupported VelocityControl setting"
            );
            let v = p
                .text()
                .unwrap_or("")
                .split_whitespace()
                .map(str::parse::<f64>)
                .collect::<std::result::Result<Vec<_>, _>>()?;
            ensure!(
                v.len() == 3 && v.iter().all(|x| x.is_finite()),
                "expected three finite velocity components"
            );
        }
        let hash = doc.fingerprint()?;
        let registry = std::env::var_os("FACTORY_GAZEBO_SYSTEMS").with_context(|| {
            format!(
                "Gazebo system requires a local grant for model {hash} in FACTORY_GAZEBO_SYSTEMS"
            )
        })?;
        let grants: BTreeMap<String, Grant> = serde_json::from_slice(&fs::read(registry)?)?;
        let grant = grants
            .into_iter()
            .find(|(id, _)| id == &hash)
            .map(|(_, v)| v)
            .with_context(|| format!("no Gazebo system grant for model {hash}"))?;
        ensure!(
            grant.library.is_absolute()
                && grant.sha256.len() == 64
                && grant.sha256.bytes().all(|c| c.is_ascii_hexdigit()),
            "invalid Gazebo system grant"
        );
        Ok(Some(Self {
            attribute: filename.range_value(),
            grant,
        }))
    }
    pub(super) fn command(
        &self,
        doc: &ModelDocument,
        dir: &Path,
        python: &OsStr,
        contacts: bool,
    ) -> Result<Command> {
        let metadata = fs::metadata(&self.grant.library)?;
        ensure!(
            metadata.is_file() && metadata.len() <= 128 * 1024 * 1024,
            "invalid Gazebo system library"
        );
        let binary = fs::read(&self.grant.library)?;
        let digest = format!("{:x}", Sha256::digest(&binary));
        ensure!(
            digest.eq_ignore_ascii_case(&self.grant.sha256),
            "Gazebo system binary digest differs from grant"
        );
        fs::write(dir.join("velocity-control.so"), binary)?;
        let mut sdf = doc.sdf.clone();
        sdf.replace_range(self.attribute.clone(), "/input/velocity-control.so");
        fs::write(dir.join("model/model.sdf"), sdf)?;
        let mut cmd = Command::new("bwrap");
        cmd.args([
            "--unshare-all",
            "--die-with-parent",
            "--new-session",
            "--clearenv",
            "--cap-drop",
            "ALL",
        ]);
        for path in ["/nix/store", "/usr", "/bin", "/lib", "/lib64", "/opt/ros"] {
            cmd.args(["--ro-bind-try", path, path]);
        }
        for key in ["PATH", "LD_LIBRARY_PATH", "PYTHONPATH", "GZ_CONFIG_PATH"] {
            if let Some(value) = std::env::var_os(key) {
                cmd.args(["--setenv", key]).arg(value);
            }
        }
        if contacts {
            let contact = std::env::var_os("FACTORY_GAZEBO_CONTACT_PLUGIN")
                .context("contact recorder path required")?;
            fs::copy(contact, dir.join("contacts.so"))?;
            cmd.args([
                "--setenv",
                "FACTORY_GAZEBO_CONTACT_PLUGIN",
                "/input/contacts.so",
            ]);
        }
        cmd.arg("--ro-bind").arg(dir).arg("/input");
        cmd.args([
            "--dev",
            "/dev",
            "--proc",
            "/proc",
            "--size",
            "536870912",
            "--tmpfs",
            "/tmp",
            "--chdir",
            "/tmp",
            "--setenv",
            "HOME",
            "/tmp",
            "--setenv",
            "FACTORY_ISOLATED_GAZEBO",
            "1",
            "--setenv",
            "OPENBLAS_NUM_THREADS",
            "1",
            "--",
        ]);
        cmd.arg(python).args(["-u", "/input/worker.py"]);
        Ok(cmd)
    }
}
