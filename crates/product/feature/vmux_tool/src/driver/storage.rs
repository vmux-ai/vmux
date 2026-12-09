use bevy::prelude::*;
use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::ToolStore;

#[derive(Component, Clone)]
pub(crate) struct Paths {
    pub(crate) root: PathBuf,
}

pub(crate) struct PathsOps<'a>(pub(crate) &'a Paths);

impl Paths {
    pub(crate) fn from_store(store: &ToolStore) -> Self {
        Self {
            root: crate::ToolStoreOps(store).root(),
        }
    }
}

impl PathsOps<'_> {
    pub(crate) fn read_manifest(self) -> Result<ManifestBytes, String> {
        match crate::driver::fs::LocalFs::read_to_string(&self.0.root.join("tools.toml")) {
            Ok(source) => Ok(ManifestBytes(Some(source))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(ManifestBytes(None)),
            Err(error) => Err(error.to_string()),
        }
    }

    pub(crate) fn read_brewfile(self) -> Result<Brewfile, String> {
        let path = self.0.root.join("Brewfile");
        Ok(Brewfile {
            exists: path.exists(),
            is_file: path.is_file(),
            source: crate::driver::fs::LocalFs::read_to_string(&path)
                .map_err(|error| error.to_string()),
        })
    }

    pub(crate) fn write_manifest(
        self,
        source: String,
        receipt: crate::storage::ManifestReceipt,
    ) -> Result<ManifestWritten, String> {
        let publication = vmux_path::AtomicFile::write_observed(
            self.0.root.join("tools.toml"),
            source.as_bytes(),
        );
        if publication.published {
            crate::storage::ManifestReceiptOps(&receipt).record();
        }
        publication
            .result
            .map(|_| ManifestWritten)
            .map_err(|error| error.to_string())
    }

    pub(crate) fn write_brewfile(self, source: String) -> Result<BrewfileWritten, String> {
        vmux_path::AtomicFile::write(self.0.root.join("Brewfile"), source.as_bytes())
            .map(|_| BrewfileWritten)
            .map_err(|error| error.to_string())
    }
}

#[derive(Component, Clone)]
pub(crate) struct MovePaths {
    pub(crate) source: PathBuf,
    pub(crate) destination: PathBuf,
}

pub(crate) struct MovePathsOps<'a>(pub(crate) &'a MovePaths);

impl MovePathsOps<'_> {
    pub(crate) fn probe(self) -> Result<Probe, String> {
        Ok(Probe {
            source: self.0.source.symlink_metadata().is_ok(),
            destination: self.0.destination.symlink_metadata().is_ok(),
        })
    }

    pub(crate) fn rename(self) -> Result<Moved, String> {
        crate::driver::fs::LocalFs::rename(&self.0.source, &self.0.destination)
            .map(|_| Moved)
            .map_err(|error| error.to_string())
    }
}

#[derive(Component)]
pub(crate) struct Probe {
    pub(crate) source: bool,
    pub(crate) destination: bool,
}

#[derive(Component)]
pub(crate) struct Moved;

#[derive(Component)]
pub(crate) struct ManifestBytes(pub(crate) Option<String>);

#[derive(Component)]
pub(crate) struct ManifestWritten;

#[derive(Component)]
pub(crate) struct BrewfileWritten;

#[derive(Component)]
pub(crate) struct Brewfile {
    pub(crate) exists: bool,
    pub(crate) is_file: bool,
    pub(crate) source: Result<String, String>,
}

pub(crate) struct BrewfileOps<'a>(pub(crate) &'a Brewfile);

impl BrewfileOps<'_> {
    pub(crate) fn merge(self, formulae: &[String], casks: &[String]) -> String {
        let desired_formulae = formulae.iter().map(String::as_str).collect::<BTreeSet<_>>();
        let desired_casks = casks.iter().map(String::as_str).collect::<BTreeSet<_>>();
        let mut seen_formulae = BTreeSet::new();
        let mut seen_casks = BTreeSet::new();
        let mut lines = Vec::new();
        for line in self.0.source.as_deref().unwrap_or_default().lines() {
            if let Some(name) = self.package(line, "brew") {
                if desired_formulae.contains(name.as_str()) {
                    seen_formulae.insert(name);
                    lines.push(line.to_string());
                }
            } else if let Some(name) = self.package(line, "cask") {
                if desired_casks.contains(name.as_str()) {
                    seen_casks.insert(name);
                    lines.push(line.to_string());
                }
            } else {
                lines.push(line.to_string());
            }
        }
        for package in formulae {
            if !seen_formulae.contains(package)
                && crate::ToolsManifestOps::valid_brew_package(package)
            {
                lines.push(format!("brew {package:?}"));
            }
        }
        for package in casks {
            if !seen_casks.contains(package) && crate::ToolsManifestOps::valid_brew_package(package)
            {
                lines.push(format!("cask {package:?}"));
            }
        }
        if lines.is_empty() {
            String::new()
        } else {
            format!("{}\n", lines.join("\n"))
        }
    }

    fn package(&self, line: &str, call: &str) -> Option<String> {
        let rest = line.trim_start().strip_prefix(call)?;
        if !rest.starts_with(char::is_whitespace) {
            return None;
        }
        let rest = rest.trim_start();
        let mut chars = rest.chars();
        let quote = chars.next()?;
        if !matches!(quote, '\'' | '"') {
            return None;
        }
        let mut escaped = false;
        let mut name = String::new();
        for character in chars {
            if escaped {
                name.push(character);
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == quote {
                return (!name.is_empty()).then_some(name);
            } else {
                name.push(character);
            }
        }
        None
    }
}
