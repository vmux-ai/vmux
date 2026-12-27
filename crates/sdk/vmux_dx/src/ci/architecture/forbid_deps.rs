use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use globset::GlobSet;

use crate::Result;

use super::spec::{ForbidDepsRule, LayerMatcher, LayerSpec};
use super::walk::WorkspaceWalker;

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
        let mut parsed = Vec::new();
        let mut crate_manifests = BTreeMap::new();
        for manifest_path in WorkspaceWalker::new(self.root).collect_manifests() {
            let rel = WorkspaceWalker::new(self.root).rel_path(&manifest_path);
            let Ok(source) = vmux_path::BoundedFile::read_following_symlinks_to_string(
                &manifest_path,
                16 * 1024 * 1024,
            ) else {
                continue;
            };
            let Ok(table) = toml::from_str::<toml::Table>(&source) else {
                continue;
            };
            let Some(crate_name) = DirectDependencies::package_name(&table) else {
                continue;
            };
            crate_manifests.insert(crate_name.clone(), rel.clone());
            parsed.push((rel, crate_name, table));
        }
        let filters = CompiledDepFilters::new(rule)?;
        let mut violations = BTreeSet::new();
        for (rel, crate_name, table) in &parsed {
            violations.extend(filters.scan_table(
                rel,
                crate_name,
                table,
                rule,
                &self.matcher,
                &crate_manifests,
            ));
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
        let Some(crate_name) = DirectDependencies::package_name(&table) else {
            return BTreeSet::new();
        };
        let Ok(filters) = CompiledDepFilters::new(rule) else {
            return BTreeSet::new();
        };
        filters.scan_table(
            rel_manifest,
            &crate_name,
            &table,
            rule,
            &self.matcher,
            &BTreeMap::new(),
        )
    }
}

struct CompiledDepFilters {
    from_globs: GlobSet,
    deny_globs: GlobSet,
}

impl CompiledDepFilters {
    fn new(rule: &ForbidDepsRule) -> Result<Self> {
        Ok(Self {
            from_globs: LayerMatcher::compile_globs(&rule.from_globs)?,
            deny_globs: LayerMatcher::compile_globs(&rule.deny_globs)?,
        })
    }

    fn scan_table(
        &self,
        rel_manifest: &str,
        crate_name: &str,
        table: &toml::Table,
        rule: &ForbidDepsRule,
        matcher: &LayerMatcher,
        crate_manifests: &BTreeMap<String, String>,
    ) -> BTreeSet<String> {
        if !self.matches_source(rel_manifest, crate_name, rule, matcher) {
            return BTreeSet::new();
        }
        let mut found = BTreeSet::new();
        for (dep_key, dep_pkg, is_optional) in DirectDependencies::extract(table).entries {
            if crate_name == dep_pkg {
                continue;
            }
            if self.is_denied(&dep_key, &dep_pkg, rule, matcher, crate_manifests)
                && !(rule.allow_optional && is_optional)
            {
                found.insert(format!("{rel_manifest}|{crate_name}|{dep_pkg}"));
            }
        }
        found
    }

    fn matches_source(
        &self,
        rel_manifest: &str,
        crate_name: &str,
        rule: &ForbidDepsRule,
        matcher: &LayerMatcher,
    ) -> bool {
        if let Some(expected_crate) = &rule.from_crate
            && expected_crate != crate_name
        {
            return false;
        }
        if !rule.from_crates.is_empty() && !rule.from_crates.iter().any(|name| name == crate_name) {
            return false;
        }
        if let Some(layer) = rule.from_layer
            && !matcher.matches_layer(rel_manifest, layer)
        {
            return false;
        }
        if !rule.from_globs.is_empty() && !self.from_globs.is_match(rel_manifest) {
            return false;
        }
        true
    }

    fn is_denied(
        &self,
        dep_key: &str,
        dep_pkg: &str,
        rule: &ForbidDepsRule,
        matcher: &LayerMatcher,
        crate_manifests: &BTreeMap<String, String>,
    ) -> bool {
        if rule
            .deny_crates
            .iter()
            .any(|entry| entry == dep_pkg || entry == dep_key)
        {
            return true;
        }
        let Some(dep_manifest) = crate_manifests.get(dep_pkg) else {
            return false;
        };
        if rule
            .deny_layers
            .iter()
            .any(|layer| matcher.matches_layer(dep_manifest, *layer))
        {
            return true;
        }
        !rule.deny_globs.is_empty() && self.deny_globs.is_match(dep_manifest)
    }
}

struct DirectDependencies {
    entries: Vec<(String, String, bool)>,
}

impl DirectDependencies {
    fn package_name(table: &toml::Table) -> Option<String> {
        table
            .get("package")
            .and_then(toml::Value::as_table)
            .and_then(|pkg| pkg.get("name"))
            .and_then(toml::Value::as_str)
            .map(str::to_string)
    }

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
