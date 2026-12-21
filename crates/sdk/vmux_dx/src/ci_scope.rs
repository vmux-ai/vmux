use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use analyze::{ScopeAnalyzer, ScopeVariants};
use comparison::Comparison;
use package::Package;
use selection::Selection;

use crate::Result;

mod analyze;
mod comparison;
mod git;
mod package;
mod rules;
mod selection;

pub struct Scope {
    root: PathBuf,
    #[cfg(test)]
    _temporary: Option<tempfile::TempDir>,
}

impl Scope {
    pub(crate) fn policy(path: &Path) -> bool {
        if path == Path::new("architecture.ron") {
            return true;
        }
        if path.file_name().is_none_or(|name| name != "ecs-policy.ron") {
            return false;
        }
        if path == Path::new("ecs-policy.ron") {
            return true;
        }
        let Some(directory) = path.parent() else {
            return false;
        };
        if directory
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
        {
            return false;
        }
        if matches!(directory.to_str(), Some("crates" | "website" | "scripts")) {
            return true;
        }
        matches!(
            directory.parent().and_then(Path::to_str),
            Some(
                "crates/app"
                    | "crates/feature"
                    | "crates/product/app"
                    | "crates/product/feature"
                    | "crates/product"
                    | "crates/sdk"
                    | "crates/util"
                    | "patches"
                    | "examples"
            )
        )
    }

    pub fn new(root: PathBuf) -> Result<Self> {
        Ok(Self {
            root: root.canonicalize()?,
            #[cfg(test)]
            _temporary: None,
        })
    }

    pub fn run(&self, args: &[OsString]) -> Result<()> {
        let comparison = Comparison::parse(args)?;
        let mut workspace = Workspace::load(&self.root)?;
        let selection = match comparison.files(&self.root)? {
            Some((base, files)) => {
                if files.iter().any(|file| rules::PathRule(file).global()) {
                    workspace.full()
                } else {
                    workspace.previous(&self.root, &base, &files)?;
                    let mut selection = workspace.select(&files)?;
                    workspace.variants(&self.root, &mut selection)?;
                    ScopeAnalyzer(&workspace).macos_lint(
                        &self.root,
                        &base,
                        &files,
                        &mut selection,
                    )?;
                    selection
                }
            }
            None => workspace.full(),
        };
        selection.emit(&workspace);
        Ok(())
    }
}

struct Workspace {
    pub(super) config: crate::project_config::DxProjectConfig,
    pub(super) packages: Vec<Package>,
    pub(super) previous: Vec<Package>,
}

impl Workspace {
    fn load(root: &Path) -> Result<Self> {
        let records = git::GitProbe::new(root).cargo_metadata()?;
        Self::parse(root, &records)
    }

    fn parse(root: &Path, records: &str) -> Result<Self> {
        let config = crate::project_config::DxProjectConfig::load(root).unwrap_or_default();
        let mut fields = records.split_terminator('\0');
        let mut packages = Vec::new();
        while let Some(name) = fields.next() {
            if name.is_empty()
                || name.starts_with('-')
                || !name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
            {
                return Err("Invalid CI package name".into());
            }
            let manifest = fields.next().ok_or("Missing CI package manifest")?;
            let dependencies = fields.next().ok_or("Missing CI package dependencies")?;
            let directory = Path::new(manifest)
                .parent()
                .ok_or("Invalid CI package manifest")?
                .strip_prefix(root)?
                .to_path_buf();
            let mut uses = BTreeSet::new();
            for name in dependencies.split(',') {
                if !name.is_empty() {
                    uses.insert(name.to_owned());
                }
            }
            packages.push(Package {
                name: name.to_owned(),
                directory,
                dependencies: uses,
            });
        }
        if packages.is_empty() {
            return Err("Cargo metadata returned no workspace packages".into());
        }
        if packages
            .iter()
            .all(|package| package.directory.starts_with("patches"))
        {
            return Err("Cargo metadata returned no owned workspace packages".into());
        }
        Ok(Self {
            config,
            packages,
            previous: Vec::new(),
        })
    }

    fn previous(&mut self, root: &Path, base: &str, files: &[PathBuf]) -> Result<()> {
        let manifests: Vec<_> = files
            .iter()
            .filter(|file| {
                file.file_name().is_some_and(|name| name == "Cargo.toml")
                    && file.starts_with("crates")
            })
            .collect();
        if manifests.is_empty() {
            return Ok(());
        }
        let probe = git::GitProbe::new(root);
        let workspace: toml::Value = toml::from_str(&String::from_utf8(
            probe.show(&format!("{base}:Cargo.toml"))?,
        )?)?;
        for manifest in manifests {
            let Some(blob) = probe.historical_blob(base, manifest, true)? else {
                continue;
            };
            self.previous.push(Package::previous(
                manifest,
                &String::from_utf8(blob)?,
                &workspace,
            )?);
        }
        Ok(())
    }

    fn variants(&self, root: &Path, selection: &mut Selection) -> Result<()> {
        ScopeVariants(self).collect(root, selection)
    }

    fn full(&self) -> Selection {
        let mut lint = BTreeSet::new();
        for package in &self.packages {
            if !package.directory.starts_with("patches") {
                lint.insert(package.name.clone());
            }
        }
        Selection {
            desktop_package: self.config.ci.desktop_package.clone(),
            dx_package: self.config.workspace.dx_package.clone(),
            packages: BTreeSet::new(),
            lint,
            workspace: true,
            lean: true,
            sdk: true,
            headless: true,
            records: true,
            render_free: true,
            tooling: true,
            macos_lint: true,
            inputs: BTreeMap::new(),
        }
    }

    fn select(&self, files: &[PathBuf]) -> Result<Selection> {
        ScopeAnalyzer(self).select(files)
    }

    pub(super) fn dependencies(&self, names: BTreeSet<String>) -> BTreeSet<String> {
        ScopeVariants(self).dependencies(names)
    }

    #[cfg(test)]
    fn macos_lint(
        &self,
        root: &Path,
        base: &str,
        files: &[PathBuf],
        selection: &mut Selection,
    ) -> Result<()> {
        ScopeAnalyzer(self).macos_lint(root, base, files, selection)
    }
}

#[cfg(test)]
mod tests;
