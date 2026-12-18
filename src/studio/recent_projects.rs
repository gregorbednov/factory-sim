use std::{
    ffi::OsString,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};

const LIMIT: usize = 6;

pub(super) struct RecentProjects {
    storage: Option<PathBuf>,
    paths: Vec<OsString>,
}

impl RecentProjects {
    pub fn load(settings: Option<&Path>) -> Self {
        let storage = settings.map(|path| path.with_file_name("recent-projects.json"));
        let paths = storage.as_deref().map_or_else(Vec::new, |path| {
            read(path).unwrap_or_else(|error| {
                log::warn!("Recent projects: {error:#}");
                Vec::new()
            })
        });
        Self { storage, paths }
    }

    pub fn paths(&self) -> impl ExactSizeIterator<Item = &Path> {
        self.paths.iter().map(Path::new)
    }

    pub fn record(&mut self, path: &Path) -> Result<()> {
        let canonical = fs::canonicalize(path)
            .with_context(|| format!("resolve {}", path.display()))?
            .into_os_string();
        promote(&mut self.paths, &canonical);
        self.update(|paths| promote(paths, &canonical))
    }

    pub fn remove(&mut self, path: &Path) -> Result<()> {
        self.update(|paths| paths.retain(|entry| entry != path.as_os_str()))
    }

    fn update(&mut self, change: impl FnOnce(&mut Vec<OsString>)) -> Result<()> {
        if let Some(storage) = &self.storage {
            let directory = storage.parent().context("invalid recent projects path")?;
            fs::create_dir_all(directory)?;
            // Each Studio process merges its changes with the current history under this lock.
            let lock = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(storage.with_extension("lock"))?;
            lock.lock()?;
            let mut paths = read(storage)?;
            change(&mut paths);
            crate::project::save_bytes(storage, &serde_json::to_vec(&paths)?)?;
            self.paths = paths;
        } else {
            change(&mut self.paths);
        }

        Ok(())
    }
}

fn read(storage: &Path) -> Result<Vec<OsString>> {
    let data = match fs::read(storage) {
        Ok(data) => data,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).with_context(|| format!("read {}", storage.display())),
    };
    let mut paths: Vec<OsString> = match serde_json::from_slice(&data) {
        Ok(paths) => paths,
        Err(error) => {
            log::warn!(
                "Ignoring invalid recent projects in {}: {error}",
                storage.display()
            );
            return Ok(Vec::new());
        }
    };
    paths.truncate(LIMIT);
    Ok(paths)
}

fn promote(paths: &mut Vec<OsString>, path: &OsString) {
    paths.retain(|entry| entry != path);
    paths.insert(0, path.clone());
    paths.truncate(LIMIT);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_projects_merge_across_instances_and_keep_unique_latest_paths() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let settings = directory.path().join("studio.json");
        let project_paths = (0..=LIMIT)
            .map(|index| {
                let path = directory.path().join(format!("line-{index}.factory"));
                fs::write(&path, [])?;
                fs::canonicalize(path)
            })
            .collect::<std::io::Result<Vec<_>>>()?;
        let mut first = RecentProjects::load(Some(&settings));
        let mut second = RecentProjects::load(Some(&settings));
        for path in &project_paths {
            first.record(path)?;
        }
        second.record(&project_paths[2])?;

        let reloaded = RecentProjects::load(Some(&settings));
        let expected = std::iter::once(project_paths[2].as_path())
            .chain(
                project_paths[1..]
                    .iter()
                    .rev()
                    .filter(|path| **path != project_paths[2])
                    .map(PathBuf::as_path),
            )
            .collect::<Vec<_>>();
        assert_eq!(reloaded.paths().collect::<Vec<_>>(), expected);
        Ok(())
    }

    #[test]
    fn remove_projects_from_history_without_touching_files() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let settings = directory.path().join("studio.json");
        let saved = directory.path().join("saved.factory");
        let missing = directory.path().join("missing.factory");
        let later = directory.path().join("later.factory");
        fs::write(&saved, b"saved project")?;
        fs::write(&missing, [])?;
        fs::write(&later, [])?;

        let mut recent = RecentProjects::load(Some(&settings));
        recent.record(&saved)?;
        recent.record(&missing)?;
        let saved = saved.canonicalize()?;
        let missing = missing.canonicalize()?;
        fs::remove_file(&missing)?;
        RecentProjects::load(Some(&settings)).record(&later)?;

        recent.remove(&saved)?;
        recent.remove(&missing)?;

        assert_eq!(fs::read(saved)?, b"saved project");
        let reloaded = RecentProjects::load(Some(&settings));
        assert_eq!(
            reloaded.paths().collect::<Vec<_>>(),
            [later.canonicalize()?]
        );
        Ok(())
    }
}
