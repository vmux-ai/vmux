use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::*;

use super::local_fs::LocalFs;
use super::write::{ManifestReceipt, ManifestReceiptOps};
use crate::Store;

#[derive(Component, Clone)]
pub(super) struct Paths {
    pub(super) config_dir: PathBuf,
    pub(super) root: PathBuf,
}

impl Paths {
    pub(super) fn from_store(store: &Store) -> Self {
        Self {
            config_dir: store.paths.config_dir().to_path_buf(),
            root: store.paths.root(),
        }
    }
}

pub(super) struct StorageIo<'a> {
    config_dir: &'a Path,
    root: &'a Path,
}

impl<'a> From<&'a Paths> for StorageIo<'a> {
    fn from(paths: &'a Paths) -> Self {
        Self {
            config_dir: &paths.config_dir,
            root: &paths.root,
        }
    }
}

impl StorageIo<'_> {
    pub(super) fn read_manifest(&self) -> Result<ManifestBytes, String> {
        match LocalFs(&self.config_dir.join("tools.ron")).read_to_string() {
            Ok(source) => Ok(ManifestBytes(Some(source))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(ManifestBytes(None)),
            Err(error) => Err(error.to_string()),
        }
    }

    pub(super) fn read_brewfile(&self) -> Result<Brewfile, String> {
        let path = self.root.join("Brewfile");
        Ok(Brewfile {
            exists: path.exists(),
            is_file: path.is_file(),
            source: LocalFs(&path)
                .read_to_string()
                .map_err(|error| error.to_string()),
        })
    }

    pub(super) fn write_manifest(
        &self,
        source: String,
        receipt: ManifestReceipt,
    ) -> Result<ManifestWritten, String> {
        let publication = vmux_path::AtomicFile::write_observed(
            self.config_dir.join("tools.ron"),
            source.as_bytes(),
        );
        if publication.published {
            ManifestReceiptOps(&receipt).record();
        }
        publication
            .result
            .map(|_| ManifestWritten)
            .map_err(|error| error.to_string())
    }

    pub(super) fn write_brewfile(&self, source: String) -> Result<BrewfileWritten, String> {
        vmux_path::AtomicFile::write(self.root.join("Brewfile"), source.as_bytes())
            .map(|_| BrewfileWritten)
            .map_err(|error| error.to_string())
    }
}

#[derive(Component)]
pub(super) struct Migrated;

#[derive(Component)]
pub(super) struct ManifestBytes(pub(super) Option<String>);

#[derive(Component)]
pub(super) struct ManifestWritten;

#[derive(Component)]
pub(super) struct BrewfileWritten;

#[derive(Component)]
pub(super) struct Brewfile {
    pub(super) exists: bool,
    pub(super) is_file: bool,
    pub(super) source: Result<String, String>,
}

pub(super) struct BrewfileMerge<'a> {
    pub(super) source: &'a str,
    pub(super) formulae: &'a [String],
    pub(super) casks: &'a [String],
}

impl From<BrewfileMerge<'_>> for String {
    fn from(merge: BrewfileMerge<'_>) -> Self {
        let desired_formulae = merge
            .formulae
            .iter()
            .map(String::as_str)
            .collect::<BTreeSet<_>>();
        let desired_casks = merge
            .casks
            .iter()
            .map(String::as_str)
            .collect::<BTreeSet<_>>();
        let mut seen_formulae = BTreeSet::new();
        let mut seen_casks = BTreeSet::new();
        let mut lines = Vec::new();
        for line in merge.source.lines() {
            if let Some(name) = Option::<String>::from(BrewfileEntry { line, call: "brew" }) {
                if desired_formulae.contains(name.as_str()) {
                    seen_formulae.insert(name);
                    lines.push(line.to_string());
                }
            } else if let Some(name) = Option::<String>::from(BrewfileEntry { line, call: "cask" })
            {
                if desired_casks.contains(name.as_str()) {
                    seen_casks.insert(name);
                    lines.push(line.to_string());
                }
            } else {
                lines.push(line.to_string());
            }
        }
        for package in merge.formulae {
            let valid = !package.is_empty()
                && !package.starts_with('-')
                && !package.contains("..")
                && package.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric()
                        || matches!(byte, b'@' | b'.' | b'_' | b'+' | b'/' | b'-')
                });
            if !seen_formulae.contains(package) && valid {
                lines.push(format!("brew {package:?}"));
            }
        }
        for package in merge.casks {
            let valid = !package.is_empty()
                && !package.starts_with('-')
                && !package.contains("..")
                && package.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric()
                        || matches!(byte, b'@' | b'.' | b'_' | b'+' | b'/' | b'-')
                });
            if !seen_casks.contains(package) && valid {
                lines.push(format!("cask {package:?}"));
            }
        }
        if lines.is_empty() {
            String::new()
        } else {
            format!("{}\n", lines.join("\n"))
        }
    }
}

struct BrewfileEntry<'a> {
    line: &'a str,
    call: &'a str,
}

impl From<BrewfileEntry<'_>> for Option<String> {
    fn from(entry: BrewfileEntry<'_>) -> Self {
        let rest = entry.line.trim_start().strip_prefix(entry.call)?;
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
