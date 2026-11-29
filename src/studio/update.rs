use super::{Language, egui};
use semver::Version;
use serde::Deserialize;
use std::{io::Read, sync::mpsc, time::Duration};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const RELEASES: &str = "https://github.com/gregorbednov/factory-sim/releases";
const NIX_GUIDE: &str = "https://gregorbednov.github.io/factory-sim/nixos/#update";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    state: String,
}

pub(super) struct Update {
    version: Version,
    notes: String,
    destination: String,
}

impl Release {
    fn newer(self, current: &Version, package: Option<&str>, nix: bool) -> Option<Update> {
        let version = Version::parse(self.tag_name.strip_prefix('v')?).ok()?;
        if self.draft
            || self.prerelease
            || !version.pre.is_empty()
            || !version.cmp_precedence(current).is_gt()
        {
            return None;
        }
        let destination = if nix {
            NIX_GUIDE.to_owned()
        } else {
            let name = format!("Factory-Sim-{version}-{}", package?);
            if !self
                .assets
                .iter()
                .any(|asset| asset.name == name && asset.state == "uploaded")
            {
                return None;
            }
            format!("{RELEASES}/download/v{version}/{name}")
        };
        Some(Update {
            notes: format!("{RELEASES}/tag/v{version}"),
            version,
            destination,
        })
    }
}

fn latest() -> Option<Update> {
    let client = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(6))
        .user_agent(concat!("Factory-Sim/", env!("CARGO_PKG_VERSION")))
        .build();
    let package = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some("Windows-x64.exe"),
        ("linux", "x86_64") => Some("Linux-x64.AppImage"),
        ("linux", "aarch64") => Some("Linux-arm64.AppImage"),
        ("macos", "aarch64") => Some("macOS-arm64.dmg"),
        ("macos", "x86_64") => Some("macOS-x64.dmg"),
        _ => None,
    };
    let release = [
        "https://api.github.com/repos/gregorbednov/factory-sim/releases/latest",
        "https://gregorbednov.github.io/factory-sim/assets/desktop-release.json",
    ]
    .into_iter()
    .find_map(|url| {
        let body = client.get(url).call().ok()?.into_reader().take(1024 * 1024);
        serde_json::from_reader::<_, Release>(body).ok()
    })?;
    release.newer(
        &Version::parse(CURRENT).ok()?,
        package,
        option_env!("FACTORY_SIM_NIX_PACKAGE").is_some(),
    )
}

pub(super) enum Check {
    Pending(mpsc::Receiver<Update>),
    Available(Update),
    Done,
}

impl Check {
    pub fn start(ctx: egui::Context) -> Self {
        let (send, recv) = mpsc::channel();
        std::thread::spawn(move || {
            if let Some(update) = latest() {
                let _ = send.send(update);
            }
            ctx.request_repaint();
        });
        Self::Pending(recv)
    }

    pub fn poll(&mut self) {
        if let Self::Pending(receiver) = self {
            *self = match receiver.try_recv() {
                Ok(update) => Self::Available(update),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => Self::Done,
            };
        }
    }

    pub fn available(&self) -> bool {
        matches!(self, Self::Available(_))
    }

    pub fn show(&mut self, ctx: &egui::Context, language: Language) -> std::io::Result<()> {
        let Self::Available(update) = self else {
            return Ok(());
        };
        let response = egui::Modal::new(egui::Id::unique("studio-update")).show(ctx, |ui| {
            ui.heading(language.text("Update available"));
            ui.label(format!("Factory Sim {}", update.version));
            ui.label(format!("{} {CURRENT}", language.text("Installed version")));
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                let notes = ui.link(language.text("What’s new")).clicked();
                let later = ui.button(language.text("Later")).clicked();
                let action = if update.destination == NIX_GUIDE {
                    "NixOS update instructions"
                } else {
                    "Download update"
                };
                let accept = ui.button(language.text(action)).clicked();
                (notes, later, accept)
            })
            .inner
        });
        let (notes, later, accept) = response.inner;
        let opened = if accept {
            open::that_detached(&update.destination)
        } else if notes {
            open::that_detached(&update.notes)
        } else {
            Ok(())
        };
        if accept || later || response.should_close() || opened.is_err() {
            *self = Self::Done;
        }
        opened
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offer_only_a_newer_stable_release_with_an_applicable_update() {
        let current = Version::parse("0.1.9").unwrap();
        let check = |tag: &str, nix: bool, platform: &str| {
            Release {
                tag_name: tag.to_owned(),
                prerelease: false,
                draft: false,
                assets: vec![Asset {
                    name: "Factory-Sim-0.1.10-Linux-arm64.AppImage".into(),
                    state: "uploaded".into(),
                }],
            }
            .newer(&current, Some(platform), nix)
        };
        assert!(
            check("v0.1.10", false, "Linux-arm64.AppImage")
                .unwrap()
                .destination
                .ends_with("Linux-arm64.AppImage")
        );
        assert!(check("v0.1.10", false, "Windows-x64.exe").is_none());
        assert_eq!(check("v0.1.10", true, "").unwrap().destination, NIX_GUIDE);
        for tag in [
            "v0.1.9",
            "v0.1.9+build",
            "v0.1.8",
            "v0.2.0-beta.1",
            "invalid",
        ] {
            assert!(check(tag, true, "").is_none());
        }
    }
}
