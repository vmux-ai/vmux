use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::path::{Path, PathBuf};

use crate::Result;

use super::scope::{CompiledGlobs, GlobMatch, LayerMatch};
use super::spec::{ForbidDepsRule, LayerMatcher, LayerSpec};
use super::walk::{RelativePath, WorkspaceWalker};

pub struct ForbidDepsScanner<'a> {
    root: &'a Path,
    matcher: LayerMatcher,
}

impl<'a> TryFrom<(&'a Path, &'a LayerSpec)> for ForbidDepsScanner<'a> {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, layers): (&'a Path, &'a LayerSpec)) -> Result<Self> {
        Ok(Self {
            root,
            matcher: LayerMatcher::try_from(layers)?,
        })
    }
}

pub struct ForbidDepsScan<'a>(pub &'a ForbidDepsScanner<'a>, pub &'a ForbidDepsRule);

impl TryFrom<ForbidDepsScan<'_>> for BTreeSet<String> {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(ForbidDepsScan(scanner, rule): ForbidDepsScan<'_>) -> Result<Self> {
        let mut parsed = Vec::new();
        let mut crate_manifests = BTreeMap::new();
        for manifest_path in Vec::<PathBuf>::from(WorkspaceWalker::Manifests(scanner.root)) {
            let rel = String::from(RelativePath(scanner.root, &manifest_path));
            let Ok(source) = vmux_path::BoundedFile::read_following_symlinks_to_string(
                &manifest_path,
                16 * 1024 * 1024,
            ) else {
                continue;
            };
            let Ok(table) = toml::from_str::<toml::Table>(&source) else {
                continue;
            };
            let Some(crate_name) = table
                .get("package")
                .and_then(toml::Value::as_table)
                .and_then(|pkg| pkg.get("name"))
                .and_then(toml::Value::as_str)
                .map(str::to_string)
            else {
                continue;
            };
            crate_manifests.insert(crate_name.clone(), rel.clone());
            parsed.push((rel, crate_name, table));
        }
        let from_globs = CompiledGlobs::try_from(rule.from_globs.as_slice())?;
        let deny_globs = CompiledGlobs::try_from(rule.deny_globs.as_slice())?;
        let mut violations = BTreeSet::new();
        for (rel, crate_name, table) in &parsed {
            if let Some(expected_crate) = &rule.from_crate
                && expected_crate != crate_name
            {
                continue;
            }
            if !rule.from_crates.is_empty()
                && !rule.from_crates.iter().any(|name| name == crate_name)
            {
                continue;
            }
            if let Some(layer) = rule.from_layer
                && !bool::from(LayerMatch::Single(&scanner.matcher, rel, layer))
            {
                continue;
            }
            if !rule.from_globs.is_empty() && !bool::from(GlobMatch(&from_globs, rel)) {
                continue;
            }
            for (dep_key, dep_pkg, is_optional) in DirectDependencies::from(table).entries {
                if crate_name == &dep_pkg || (rule.allow_optional && is_optional) {
                    continue;
                }
                let denied = rule
                    .deny_crates
                    .iter()
                    .any(|entry| entry == &dep_pkg || entry == &dep_key)
                    || crate_manifests.get(&dep_pkg).is_some_and(|dep_manifest| {
                        rule.deny_layers.iter().any(|layer| {
                            bool::from(LayerMatch::Single(&scanner.matcher, dep_manifest, *layer))
                        }) || (!rule.deny_globs.is_empty()
                            && bool::from(GlobMatch(&deny_globs, dep_manifest)))
                    });
                if denied {
                    violations.insert(format!("{rel}|{crate_name}|{dep_pkg}"));
                }
            }
        }
        Ok(violations)
    }
}

struct DirectDependencies {
    entries: Vec<(String, String, bool)>,
}

impl From<&toml::Table> for DirectDependencies {
    fn from(table: &toml::Table) -> Self {
        let mut sections = Vec::new();
        if let Some(section) = table.get("dependencies").and_then(toml::Value::as_table) {
            sections.push(section);
        }
        if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
            for target_table in targets.values().filter_map(toml::Value::as_table) {
                if let Some(section) = target_table
                    .get("dependencies")
                    .and_then(toml::Value::as_table)
                {
                    sections.push(section);
                }
            }
        }
        let mut entries = Vec::new();
        for section in sections {
            for (dep_key, dep_value) in section {
                let dep_table = dep_value.as_table();
                let dep_pkg = dep_table
                    .and_then(|tbl| tbl.get("package"))
                    .and_then(toml::Value::as_str)
                    .unwrap_or(dep_key.as_str())
                    .to_string();
                let is_optional = dep_table
                    .and_then(|tbl| tbl.get("optional"))
                    .and_then(toml::Value::as_bool)
                    .unwrap_or(false);
                entries.push((dep_key.clone(), dep_pkg, is_optional));
            }
        }
        Self { entries }
    }
}
