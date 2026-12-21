use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::Result;
use crate::driver::fs::DxFsIo;

use super::spec::{ForbidDepsRule, LayerMatcher, LayerSpec};

pub struct ForbidDepsScanner<'a> {
    root: &'a Path,
    matcher: LayerMatcher,
}

impl<'a> ForbidDepsScanner<'a> {
    pub fn new(root: &'a Path, layers: &'a LayerSpec) -> Result<Self> {
        Ok(Self {
            root,
            matcher: LayerMatcher::new(layers)?,
        })
    }

    pub fn scan(&self, rule: &ForbidDepsRule) -> Result<BTreeSet<String>> {
        let mut walker = ManifestWalker {
            manifests: Vec::new(),
        };
        walker.collect(self.root);
        walker.manifests.sort();
        let mut violations = BTreeSet::new();
        for manifest_path in walker.manifests {
            let rel = manifest_path
                .strip_prefix(self.root)
                .unwrap_or(&manifest_path)
                .to_string_lossy()
                .replace('\\', "/");
            let Ok(source) = DxFsIo::read_to_string(&manifest_path) else {
                continue;
            };
            violations.extend(self.scan_manifest(&rel, &source, rule));
        }
        Ok(violations)
    }

    pub fn scan_manifest(
        &self,
        rel_manifest: &str,
        manifest_source: &str,
        rule: &ForbidDepsRule,
    ) -> BTreeSet<String> {
        let Ok(table) = toml::from_str::<toml::Table>(manifest_source) else {
            return BTreeSet::new();
        };
        let Some(crate_name) = table
            .get("package")
            .and_then(toml::Value::as_table)
            .and_then(|pkg| pkg.get("name"))
            .and_then(toml::Value::as_str)
        else {
            return BTreeSet::new();
        };
        if let Some(expected_crate) = &rule.from_crate
            && expected_crate != crate_name
        {
            return BTreeSet::new();
        }
        if let Some(layer) = rule.from_layer
            && !self.matcher.matches_layer(rel_manifest, layer)
        {
            return BTreeSet::new();
        }
        let mut found = BTreeSet::new();
        let deps = DirectDependencies::extract(&table);
        for (dep_key, dep_pkg, is_optional) in deps.entries {
            if crate_name == dep_pkg {
                continue;
            }
            let denied = rule
                .deny_crates
                .iter()
                .any(|entry| entry == &dep_pkg || entry == &dep_key);
            if denied && !(rule.allow_optional && is_optional) {
                found.insert(format!("{rel_manifest}|{crate_name}|{dep_pkg}"));
            }
        }
        found
    }
}

struct DirectDependencies {
    entries: Vec<(String, String, bool)>,
}

impl DirectDependencies {
    fn extract(table: &toml::Table) -> Self {
        let mut entries = Vec::new();
        if let Some(section) = table.get("dependencies").and_then(toml::Value::as_table) {
            Self::push_table(section, &mut entries);
        }
        if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
            for target_table in targets.values().filter_map(toml::Value::as_table) {
                if let Some(section) = target_table
                    .get("dependencies")
                    .and_then(toml::Value::as_table)
                {
                    Self::push_table(section, &mut entries);
                }
            }
        }
        Self { entries }
    }

    fn push_table(section: &toml::Table, entries: &mut Vec<(String, String, bool)>) {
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
}

struct ManifestWalker {
    manifests: Vec<PathBuf>,
}

impl ManifestWalker {
    fn collect(&mut self, dir: &Path) {
        let Ok(paths) = DxFsIo::read_dir_paths(dir) else {
            return;
        };
        for path in paths {
            let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
                continue;
            };
            if path.is_dir() {
                if matches!(
                    name,
                    "target" | ".git" | "node_modules" | ".vmux" | "patches" | "lints"
                ) {
                    continue;
                }
                self.collect(&path);
            } else if name == "Cargo.toml" {
                self.manifests.push(path);
            }
        }
    }
}
