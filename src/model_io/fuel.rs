use super::*;
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use sha2::{Digest, Sha256};
use std::io::Read;

const SEGMENT: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'?')
    .add(b'/')
    .add(b'\\')
    .add(b'{')
    .add(b'}')
    .add(b'<')
    .add(b'>')
    .add(b'`');
fn segment(name: &str) -> Result<String> {
    ensure!(
        portable(Path::new(name))
            && !name.contains('/')
            && name.trim() == name
            && !name.chars().any(char::is_control),
        "invalid Fuel owner or model name"
    );
    Ok(utf8_percent_encode(name, SEGMENT).to_string())
}

fn unpack(archive: &Path, root: &Path) -> Result<String> {
    let mut zip = zip::ZipArchive::new(fs::File::open(archive)?)?;
    ensure!(zip.len() <= 32768, "too many files in Fuel model");
    let mut remaining = factory::MAX_BYTES;
    for i in 0..zip.len() {
        let mut member = zip.by_index(i)?;
        let raw_name = member.name()?;
        let name = raw_name.trim_end_matches('/');
        ensure!(portable(Path::new(name)), "invalid Fuel resource path");
        let dest = root.join(name);
        ensure!(
            member.unix_mode().is_none_or(|mode| !matches!(
                mode & 0o170000,
                0o120000 | 0o060000 | 0o020000 | 0o010000 | 0o140000
            )),
            "expected regular files or directories in Fuel archive"
        );
        if member.is_dir() {
            fs::create_dir_all(dest)?;
            continue;
        }
        let size = member.size();
        ensure!(size <= remaining, "Fuel archive exceeds model size limit");
        fs::create_dir_all(dest.parent().context("invalid archive path")?)?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dest)?;
        let count = std::io::copy(&mut (&mut member).take(size + 1), &mut file)?;
        ensure!(count == size, "wrong uncompressed resource size");
        remaining -= count;
    }
    let mut digest = Sha256::new();
    std::io::copy(&mut fs::File::open(archive)?, &mut digest)?;
    Ok(format!("{digest:x}", digest = digest.finalize()))
}

pub(super) fn fetch(
    owner: &str,
    name: &str,
    version: u32,
    cache: Option<&Path>,
    offline: bool,
) -> Result<ModelDocument> {
    let owner = segment(owner)?;
    let quoted = segment(name)?;
    ensure!(
        version > 0,
        "Fuel requires an explicit positive model version"
    );
    let url = format!("https://fuel.gazebosim.org/1.0/{owner}/models/{quoted}/{version}");
    let cache = cache
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os("GZ_FUEL_CACHE_PATH").map(PathBuf::from))
        .or_else(|| {
            std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                .map(|p| PathBuf::from(p).join(".gz/fuel"))
        });
    let cached = cache.map(|p| {
        p.join("fuel.gazebosim.org")
            .join(
                percent_encoding::percent_decode_str(&owner)
                    .decode_utf8_lossy()
                    .to_lowercase(),
            )
            .join("models")
            .join(name.to_lowercase())
            .join(version.to_string())
    });
    let stage = tempfile::tempdir()?;
    let mut checksum = None;
    let dir = if let Some(cached) = cached.filter(|p| p.join("model.config").is_file()) {
        cached
    } else {
        ensure!(
            !offline,
            "requested Fuel version is absent from the local cache"
        );
        let archive = stage.path().join("model.zip");
        let target = stage.path().join("model");
        fs::create_dir(&target)?;
        let output = Process::new("curl")
            .args([
                "--fail",
                "--silent",
                "--show-error",
                "--location",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--max-time",
                "120",
                "--max-filesize",
            ])
            .arg(factory::MAX_BYTES.to_string())
            .arg("--output")
            .arg(&archive)
            .arg(format!("{url}/{quoted}.zip"))
            .output()
            .context("start curl for versioned Fuel download")?;
        ensure!(
            output.status.success(),
            "Fuel download failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
        checksum = Some(unpack(&archive, &target)?);
        target
    };
    let config = fs::read_to_string(dir.join("model.config"))?;
    let doc = xml(&config)?;
    let entries: Vec<_> = doc
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("sdf"))
        .collect();
    ensure!(
        entries.len() == 1,
        "Fuel model.config must select one SDF description"
    );
    let sdf = Path::new(entries[0].text().context("empty Fuel SDF name")?.trim());
    ensure!(portable(sdf), "invalid Fuel SDF filename");
    let root = dir.canonicalize()?;
    let source = dir.join(sdf).canonicalize()?;
    ensure!(
        source.starts_with(&root),
        "Fuel description outside package"
    );
    let mut aliases = vec![format!("{}={}", name.to_lowercase(), root.display())];
    if name.to_lowercase() != name {
        aliases.push(format!("{name}={}", root.display()));
    }
    let mut model = ModelDocument::import_from(
        &source,
        &[root.clone()],
        &aliases,
        false,
        &[],
        Some((format!("{url}/files/"), root)),
        false,
    )?;
    model
        .conversion_notes
        .push(format!("Gazebo Fuel model {url}"));
    if let Some(digest) = checksum {
        model
            .conversion_notes
            .push(format!("Fuel archive SHA-256 {digest}"));
    }
    model
        .resources
        .insert("fuel-model.config".into(), STANDARD.encode(config));
    model.validate()?;
    Ok(model)
}
