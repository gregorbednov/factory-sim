// Built-in samples use the same .factory files that users open from disk.
use factory_core as factory;
use std::{env, fs, path::{Path, PathBuf}};

fn main() -> anyhow::Result<()> {
    write_build_inputs(Path::new(env!("CARGO_MANIFEST_DIR")))
}

pub(crate) fn write_build_inputs(root: &Path) -> anyhow::Result<()> {
    let root = root.canonicalize()?;
    println!("cargo:rustc-env=FACTORY_SOURCE_ROOT={}", root.display());
    let lock_path = root.join("Cargo.lock");
    println!("cargo:rerun-if-changed={}", lock_path.display());
    let lock = fs::read_to_string(lock_path)?;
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
    let examples = root.join("examples");
    println!("cargo:rerun-if-changed={}", examples.display());
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for entry in fs::read_dir(examples)? {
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
