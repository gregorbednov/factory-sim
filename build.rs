// Built-in samples use the same .factory files that users open from disk.
#[allow(dead_code)]
#[path = "src/factory.rs"]
mod factory;
use std::{env, fs, path::PathBuf};
fn main() -> anyhow::Result<()> {
    println!("cargo:rerun-if-changed=Cargo.lock");
    let lock = fs::read_to_string("Cargo.lock")?;
    for (package, key) in [
        ("rapier3d", "FACTORY_RAPIER_VERSION"),
        ("k", "FACTORY_K_VERSION"),
    ] {
        let name = format!("name = \"{package}\"");
        let version = lock
            .split("[[package]]")
            .find(|entry| entry.lines().any(|line| line == name))
            .and_then(|entry| {
                entry
                    .lines()
                    .find_map(|line| line.strip_prefix("version = \"")?.strip_suffix('"'))
            })
            .ok_or_else(|| anyhow::anyhow!("missing locked version for {package}"))?;
        println!("cargo:rustc-env={key}={version}");
    }
    println!("cargo:rerun-if-changed=examples");
    println!("cargo:rerun-if-changed=src/factory.rs");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for entry in fs::read_dir("examples")? {
        let path = entry?.path();
        if path.extension().is_none_or(|ext| ext != "factory") {
            continue;
        }
        let data = fs::read(&path)?;
        let mut reader = factory::Reader::new(&data)?;
        let value = reader.content()?;
        let name = path.file_stem().unwrap().to_str().unwrap();
        if reader.has_plan() {
            fs::write(
                out.join(format!("{name}.planning.json")),
                serde_json::to_vec(&value["production_model"])?,
            )?;
        }
        fs::write(
            out.join(format!("{name}.json")),
            serde_json::to_vec(&value)?,
        )?;
    }
    Ok(())
}
