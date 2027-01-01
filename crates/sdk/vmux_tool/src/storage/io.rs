use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use bevy_ecs::prelude::*;
use vmux_path::{AtomicPublication, BoundedRegular};

use super::local_fs::MAX_CONFIG_READ_BYTES;
use super::write::ManifestReceipt;
use crate::Store;

#[derive(Component, Clone)]
pub(super) struct Paths {
    pub(super) config_dir: PathBuf,
    pub(super) root: PathBuf,
}

impl From<&Store> for Paths {
    fn from(store: &Store) -> Self {
        Self {
            config_dir: store.paths.config_dir.clone(),
            root: store.paths.config_dir.join("tools"),
        }
    }
}

impl TryFrom<&Paths> for ManifestBytes {
    type Error = String;

    fn try_from(paths: &Paths) -> Result<Self, Self::Error> {
        match String::try_from(BoundedRegular(
            (paths.config_dir.join("tools.ron")).as_ref(),
            MAX_CONFIG_READ_BYTES,
        )) {
            Ok(source) => Ok(Self(Some(source))),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self(None)),
            Err(error) => Err(error.to_string()),
        }
    }
}

impl TryFrom<&Paths> for Brewfile {
    type Error = String;

    fn try_from(paths: &Paths) -> Result<Self, Self::Error> {
        let path = paths.root.join("Brewfile");
        Ok(Self {
            exists: path.exists(),
            is_file: path.is_file(),
            source: String::try_from(BoundedRegular(path.as_ref(), MAX_CONFIG_READ_BYTES))
                .map_err(|error| error.to_string()),
        })
    }
}

impl TryFrom<(&Paths, String, ManifestReceipt)> for ManifestWritten {
    type Error = String;

    fn try_from(
        (paths, source, receipt): (&Paths, String, ManifestReceipt),
    ) -> Result<Self, String> {
        let path = paths.config_dir.join("tools.ron");
        let publication = AtomicPublication::from((path.as_path(), source.as_bytes(), None));
        if publication.published {
            receipt.0.store(true, Ordering::Release);
        }
        publication
            .result
            .map(|_| Self)
            .map_err(|error| error.to_string())
    }
}

impl TryFrom<(&Paths, String)> for BrewfileWritten {
    type Error = String;

    fn try_from((paths, source): (&Paths, String)) -> Result<Self, Self::Error> {
        AtomicPublication::from(((paths.root.join("Brewfile")).as_ref(), source.as_bytes()))
            .result
            .map(|_| Self)
            .map_err(|error| error.to_string())
    }
}

#[derive(Component)]
pub struct Migrated;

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
