use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Output};

use analyze::{MacosLintCheck, SelectedScope, VariantsApplied};
use comparison::{Comparison, ComparisonFiles};
use git::{CargoMetadataRecords, GitBlob, GitProbe, HistoricalBlob};
use package::Package;
use selection::{EmittedScope, RustPackages, Selection};

use crate::Result;
use crate::ci::check::CheckScope;
use crate::environment::{CommandSpec, EnvVar};
use crate::execution::Execution;

mod analyze;
mod comparison;
mod git;
mod package;
mod rules;
mod selection;

#[cfg(test)]
pub struct Scope {
    root: PathBuf,
    _temporary: Option<tempfile::TempDir>,
}

#[derive(Clone, Copy)]
pub(crate) struct PolicyPath(pub(crate) bool);

impl From<&Path> for PolicyPath {
    fn from(path: &Path) -> Self {
        if path == Path::new("architecture.ron") {
            return Self(true);
        }
        if path.file_name().is_none_or(|name| name != "ecs-policy.ron") {
            return Self(false);
        }
        if path == Path::new("ecs-policy.ron") {
            return Self(true);
        }
        let Some(directory) = path.parent() else {
            return Self(false);
        };
        if directory
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Self(false);
        }
        if matches!(directory.to_str(), Some("crates" | "website" | "scripts")) {
            return Self(true);
        }
        Self(matches!(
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
        ))
    }
}

pub(super) struct ScopeRun;

impl TryFrom<(PathBuf, &[OsString])> for ScopeRun {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, args): (PathBuf, &[OsString])) -> Result<Self> {
        let root = root.canonicalize()?;
        let comparison = Comparison::try_from(args)?;
        let mut workspace = Workspace::try_from(root.as_path())?;
        let selection = match ComparisonFiles::try_from((&comparison, root.as_path()))?.0 {
            Some((base, files)) => {
                if files.iter().any(|file| bool::from(rules::PathRule(file))) {
                    FullSelection::from(&workspace).0
                } else {
                    let probe = GitProbe::from(root.as_path());
                    PreviousPackagesLoaded::try_from((
                        &mut workspace,
                        &probe,
                        base.as_str(),
                        files.as_slice(),
                    ))?;
                    let mut selection = SelectedScope::try_from((&workspace, files.as_slice()))?.0;
                    VariantsApplied::try_from((&workspace, root.as_path(), &mut selection))?;
                    MacosLintCheck::try_from((
                        root.as_path(),
                        base.as_str(),
                        files.as_slice(),
                        &mut selection,
                    ))?;
                    selection
                }
            }
            None => FullSelection::from(&workspace).0,
        };
        let _ = EmittedScope::from((&selection, &workspace));
        Ok(Self)
    }
}

struct Workspace {
    pub(super) config: crate::project_config::DxProjectConfig,
    pub(super) packages: Vec<Package>,
    pub(super) previous: Vec<Package>,
}

impl TryFrom<(&Path, &str)> for Workspace {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, records): (&Path, &str)) -> Result<Self> {
        let config = crate::project_config::DxProjectConfig::try_from(root).unwrap_or_default();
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
}

impl TryFrom<&Path> for Workspace {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(root: &Path) -> Result<Self> {
        let probe = GitProbe::from(root);
        let records = CargoMetadataRecords::try_from(&probe)?.0;
        Self::try_from((root, records.as_str()))
    }
}

struct PreviousPackagesLoaded;

impl TryFrom<(&mut Workspace, &GitProbe<'_>, &str, &[PathBuf])> for PreviousPackagesLoaded {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (workspace, probe, base, files): (&mut Workspace, &GitProbe<'_>, &str, &[PathBuf]),
    ) -> Result<Self> {
        let manifests: Vec<_> = files
            .iter()
            .filter(|file| {
                file.file_name().is_some_and(|name| name == "Cargo.toml")
                    && file.starts_with("crates")
            })
            .collect();
        if manifests.is_empty() {
            return Ok(Self);
        }
        let root_manifest = GitBlob::try_from((probe, format!("{base}:Cargo.toml").as_str()))?.0;
        let root_toml: toml::Value = toml::from_str(&String::from_utf8(root_manifest)?)?;
        for manifest in manifests {
            let Some(blob) = HistoricalBlob::try_from((probe, base, manifest.as_path(), true))?.0
            else {
                continue;
            };
            workspace.previous.push(Package::try_from((
                manifest.as_path(),
                String::from_utf8(blob)?.as_str(),
                &root_toml,
            ))?);
        }
        Ok(Self)
    }
}

struct FullSelection(Selection);

impl From<&Workspace> for FullSelection {
    fn from(workspace: &Workspace) -> Self {
        let mut lint = BTreeSet::new();
        for package in &workspace.packages {
            if !package.directory.starts_with("patches") {
                lint.insert(package.name.clone());
            }
        }
        Self(Selection {
            desktop_package: workspace.config.ci.desktop_package.clone(),
            dx_package: workspace.config.workspace.dx_package.clone(),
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
        })
    }
}

#[cfg(test)]
impl Workspace {
    fn load(root: &Path) -> Result<Self> {
        Self::try_from(root)
    }

    fn parse(root: &Path, records: &str) -> Result<Self> {
        Self::try_from((root, records))
    }

    fn previous(&mut self, root: &Path, base: &str, files: &[PathBuf]) -> Result<()> {
        let probe = GitProbe::from(root);
        PreviousPackagesLoaded::try_from((self, &probe, base, files))?;
        Ok(())
    }

    fn variants(&self, root: &Path, selection: &mut Selection) -> Result<()> {
        VariantsApplied::try_from((self, root, selection))?;
        Ok(())
    }

    fn full(&self) -> Selection {
        FullSelection::from(self).0
    }

    fn select(&self, files: &[PathBuf]) -> Result<Selection> {
        SelectedScope::try_from((self, files)).map(|value| value.0)
    }

    pub(super) fn dependencies(&self, names: BTreeSet<String>) -> BTreeSet<String> {
        analyze::DependencySet::from((self, names)).0
    }

    fn macos_lint(
        &self,
        root: &Path,
        base: &str,
        files: &[PathBuf],
        selection: &mut Selection,
    ) -> Result<()> {
        MacosLintCheck::try_from((root, base, files, selection))?;
        Ok(())
    }
}

struct JsonWorkspace(Workspace);

impl TryFrom<&Path> for JsonWorkspace {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(root: &Path) -> Result<Self> {
        let env = crate::environment::Environment::default();
        let cargo = EnvVar::from((&env, "CARGO_BIN"))
            .0
            .unwrap_or_else(|| OsStr::new("cargo"))
            .to_owned();
        let mut command = Command::from(CommandSpec(&env, cargo, root));
        command.args(["metadata", "--locked", "--no-deps", "--format-version=1"]);
        let output = Output::try_from(Execution::from(command))?;
        let value: serde_json::Value = serde_json::from_slice(&output.stdout)?;
        let raw_packages = value
            .get("packages")
            .and_then(serde_json::Value::as_array)
            .ok_or("Cargo metadata missing packages array")?;
        let config = crate::project_config::DxProjectConfig::try_from(root).unwrap_or_default();
        let mut packages = Vec::new();
        for entry in raw_packages {
            let Some(name) = entry.get("name").and_then(serde_json::Value::as_str) else {
                continue;
            };
            let Some(manifest) = entry
                .get("manifest_path")
                .and_then(serde_json::Value::as_str)
            else {
                continue;
            };
            let Some(parent) = Path::new(manifest).parent() else {
                continue;
            };
            let directory = match parent.strip_prefix(root) {
                Ok(rel) => rel.to_path_buf(),
                Err(_) => match parent.canonicalize() {
                    Ok(canon) => match canon.strip_prefix(root) {
                        Ok(rel) => rel.to_path_buf(),
                        Err(_) => continue,
                    },
                    Err(_) => continue,
                },
            };
            let mut dependencies = BTreeSet::new();
            if let Some(deps) = entry
                .get("dependencies")
                .and_then(serde_json::Value::as_array)
            {
                for dep in deps {
                    if let Some(dep_name) = dep.get("name").and_then(serde_json::Value::as_str) {
                        dependencies.insert(dep_name.to_owned());
                    }
                }
            }
            packages.push(Package {
                name: name.to_owned(),
                directory,
                dependencies,
            });
        }
        if packages.is_empty() {
            return Err("Cargo metadata returned no workspace packages".into());
        }
        Ok(Self(Workspace {
            config,
            packages,
            previous: Vec::new(),
        }))
    }
}

pub(crate) struct ScopeFilesQuery<'a> {
    pub(crate) root: &'a Path,
    pub(crate) base_ref: &'a str,
    pub(crate) merge_base: Option<&'a str>,
    pub(crate) files: &'a [PathBuf],
}

impl TryFrom<ScopeFilesQuery<'_>> for CheckScope {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(query: ScopeFilesQuery<'_>) -> Result<Self> {
        let root = query.root.canonicalize()?;
        let mut workspace = JsonWorkspace::try_from(root.as_path())?.0;
        let changed_files: Vec<String> = query
            .files
            .iter()
            .map(|path| path.to_string_lossy().replace('\\', "/"))
            .collect();
        if query.files.is_empty() {
            return Ok(Self {
                full_workspace: false,
                base_ref: query.base_ref.to_owned(),
                changed_files,
                test_packages: Vec::new(),
                lint_packages: Vec::new(),
            });
        }
        if query
            .files
            .iter()
            .any(|file| bool::from(rules::PathRule(file)))
        {
            return Ok(Self {
                full_workspace: true,
                base_ref: query.base_ref.to_owned(),
                changed_files,
                test_packages: Vec::new(),
                lint_packages: Vec::new(),
            });
        }
        if let Some(merge_base) = query.merge_base {
            let probe = GitProbe::from(root.as_path());
            let _ =
                PreviousPackagesLoaded::try_from((&mut workspace, &probe, merge_base, query.files));
        }
        let selection = match SelectedScope::try_from((&workspace, query.files)) {
            Ok(selection) => selection.0,
            Err(_) => {
                return Ok(Self {
                    full_workspace: true,
                    base_ref: query.base_ref.to_owned(),
                    changed_files,
                    test_packages: Vec::new(),
                    lint_packages: Vec::new(),
                });
            }
        };
        if selection.workspace {
            return Ok(Self {
                full_workspace: true,
                base_ref: query.base_ref.to_owned(),
                changed_files,
                test_packages: Vec::new(),
                lint_packages: Vec::new(),
            });
        }
        let mut test_set = RustPackages::from(&selection).0;
        if let Some(dx_pkg) = selection.dx_package.as_ref()
            && selection.lint.contains(dx_pkg)
        {
            test_set.insert(dx_pkg.clone());
        }
        Ok(Self {
            full_workspace: false,
            base_ref: query.base_ref.to_owned(),
            changed_files,
            test_packages: test_set.into_iter().collect(),
            lint_packages: selection.lint.into_iter().collect(),
        })
    }
}

#[cfg(test)]
mod tests;
