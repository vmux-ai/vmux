use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use comparison::Comparison;
use package::Package;
use selection::Selection;

use crate::Result;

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
                if files.iter().any(|file| rules::global(file)) {
                    workspace.full()
                } else {
                    workspace.previous(&self.root, &base, &files)?;
                    let mut selection = workspace.select(&files)?;
                    workspace.variants(&self.root, &mut selection)?;
                    workspace.macos_lint(&self.root, &base, &files, &mut selection)?;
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
    pub(super) packages: Vec<Package>,
    pub(super) previous: Vec<Package>,
}

impl Workspace {
    fn load(root: &Path) -> Result<Self> {
        let records = git::GitProbe::new(root).cargo_metadata()?;
        Self::parse(root, &records)
    }

    fn parse(root: &Path, records: &str) -> Result<Self> {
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
        if selection.workspace {
            return Ok(());
        }
        let packages = selection.rust_packages();
        if !packages.is_empty() {
            let mut args = Vec::new();
            for package in &packages {
                args.extend(["-p", package.as_str()]);
            }
            selection
                .inputs
                .insert("test-rust".into(), self.tree(root, &args)?);
        }
        if selection.sdk {
            let mut sdk = self.tree(root, &["--manifest-path", "tests/sdk/core/Cargo.toml"])?;
            sdk.extend(self.tree(root, &["--manifest-path", "tests/sdk/host/Cargo.toml"])?);
            for package in [
                "vmux_ecs",
                "vmux_project",
                "vmux_extension",
                "vmux_flex",
                "vmux_layout",
            ] {
                sdk.extend(self.dependencies(BTreeSet::from([package.to_owned()])));
            }
            selection.inputs.insert("test-sdk".into(), sdk);
        }
        for (key, enabled, args) in [
            (
                "test-features",
                selection.headless,
                &[
                    "-p",
                    "vmux_app",
                    "--no-default-features",
                    "--features",
                    "daemon,mcp",
                ][..],
            ),
            ("test-desktop", selection.lean, &["-p", "vmux_desktop"][..]),
            (
                "records",
                selection.records,
                &[
                    "-p",
                    "vmux_ecs",
                    "--no-default-features",
                    "--features",
                    "store,records",
                ][..],
            ),
            (
                "render-free",
                selection.render_free,
                &["-p", "vmux_session", "--no-default-features"][..],
            ),
        ] {
            if enabled {
                selection.inputs.insert(key.into(), self.tree(root, args)?);
            }
        }
        Ok(())
    }

    fn tree(&self, root: &Path, args: &[&str]) -> Result<BTreeSet<String>> {
        let output = git::GitProbe::new(root).cargo_tree(args)?;
        let mut names = BTreeSet::new();
        for line in output.lines() {
            let Some(name) = line.split_whitespace().next() else {
                continue;
            };
            if self.packages.iter().any(|package| package.name == name) {
                names.insert(name.to_owned());
            }
        }
        if names.is_empty() {
            return Err("Cargo tree returned no owned CI inputs".into());
        }
        loop {
            let before = names.len();
            for package in &self.previous {
                if names.contains(&package.name)
                    || self.packages.iter().any(|current| {
                        current.directory == package.directory && names.contains(&current.name)
                    })
                {
                    names.extend(self.dependencies(package.dependencies.clone()));
                }
            }
            if names.len() == before {
                break;
            }
        }
        Ok(names)
    }

    pub(super) fn dependencies(&self, mut names: BTreeSet<String>) -> BTreeSet<String> {
        loop {
            let before = names.len();
            for package in self.packages.iter().chain(&self.previous) {
                if names.contains(&package.name)
                    || self.packages.iter().any(|current| {
                        current.directory == package.directory && names.contains(&current.name)
                    })
                {
                    names.insert(package.name.clone());
                    names.extend(package.dependencies.clone());
                }
            }
            if names.len() == before {
                return names;
            }
        }
    }

    fn full(&self) -> Selection {
        let mut lint = BTreeSet::new();
        for package in &self.packages {
            if !package.directory.starts_with("patches") {
                lint.insert(package.name.clone());
            }
        }
        Selection {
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

    fn macos_lint(
        &self,
        root: &Path,
        base: &str,
        files: &[PathBuf],
        selection: &mut Selection,
    ) -> Result<()> {
        if selection.macos_lint || selection.workspace {
            selection.macos_lint = true;
            return Ok(());
        }
        for file in files {
            if rules::documentation(file) || Scope::policy(file) || rules::auxiliary_workflow(file)
            {
                continue;
            }
            if rules::macos_path(file) {
                selection.macos_lint = true;
                return Ok(());
            }
            let current = root.join(file);
            if current.is_file() {
                let bytes = crate::driver::fs::DxFsIo::read(&current)?;
                if rules::mentions_macos_cfg(&bytes) {
                    selection.macos_lint = true;
                    return Ok(());
                }
            }
            if let Some(previous) = git::GitProbe::new(root).historical_blob(base, file, false)?
                && rules::mentions_macos_cfg(&previous)
            {
                selection.macos_lint = true;
                return Ok(());
            }
        }
        Ok(())
    }

    fn select(&self, files: &[PathBuf]) -> Result<Selection> {
        let mut selected = BTreeSet::new();
        let mut lean = false;
        let mut policy = false;
        let mut sdk = false;
        for file in files {
            let independent = (file.starts_with("website")
                && !self
                    .packages
                    .iter()
                    .any(|package| package.directory.starts_with("website")))
                || (file.starts_with("patches/cargo-packager")
                    && !self
                        .packages
                        .iter()
                        .any(|package| package.directory.starts_with("patches/cargo-packager")));
            let consumer = file.starts_with("tests/sdk/core") || file.starts_with("tests/sdk/host");
            if Scope::policy(file)
                || independent
                || consumer
                || matches!(
                    file.to_str(),
                    Some("docs/architecture.md" | "docs/dx/architecture.md")
                )
            {
                if !self.packages.iter().any(|package| {
                    package.name == "vmux_dx"
                        && package.directory == Path::new("crates/feature/vmux_dx")
                }) {
                    return Err("CI policy inputs require the canonical vmux_dx package".into());
                }
                policy = true;
                sdk |= consumer;
                continue;
            }
            if rules::documentation(file) || rules::auxiliary_workflow(file) {
                continue;
            }
            sdk |= rules::framework(file);
            if rules::global(file) {
                return Ok(self.full());
            }
            let owner = self
                .packages
                .iter()
                .chain(&self.previous)
                .filter(|package| file.starts_with(&package.directory))
                .max_by_key(|package| package.directory.components().count());
            let Some(owner) = owner else {
                return Err(format!("CI input has no package owner: {}", file.display()).into());
            };
            for package in self.packages.iter().chain(&self.previous) {
                if package.directory == owner.directory {
                    lean |= package.name == "vmux_desktop";
                    selected.insert(package.name.clone());
                }
            }
        }
        Ok(self.selection(selected, files, lean, sdk, policy))
    }

    fn selection(
        &self,
        mut selected: BTreeSet<String>,
        files: &[PathBuf],
        lean: bool,
        mut sdk: bool,
        policy: bool,
    ) -> Selection {
        selected.retain(|name| self.packages.iter().any(|package| package.name == *name));
        let lean = lean && selected.contains("vmux_desktop");
        let tooling = selected.contains("vmux_dx") || selected.contains("vmux_cli");
        let headless = selected.contains("vmux_app");
        sdk |= headless;
        let render_free = selected.contains("vmux_session");
        let records = selected.contains("vmux_ecs")
            && files.iter().any(|file| {
                file.starts_with("crates/sdk/vmux_ecs")
                    && !file.starts_with("crates/sdk/vmux_ecs/src/cli")
                    && file != Path::new("crates/sdk/vmux_ecs/src/cli.rs")
                    && !Scope::policy(file)
            });
        let (mut packages, mut lint) = (BTreeSet::new(), BTreeSet::new());
        if policy {
            selected.insert("vmux_dx".into());
        }
        for package in &self.packages {
            if selected.contains(&package.name) && package.name != "vmux_dx" {
                packages.insert(package.name.clone());
            }
            if selected.contains(&package.name) && !package.directory.starts_with("patches") {
                lint.insert(package.name.clone());
            }
        }
        let macos_lint = lean
            || tooling
            || selected.contains("vmux_native")
            || files.iter().any(|file| rules::macos_path(file));
        Selection {
            packages,
            lint,
            workspace: false,
            lean,
            sdk,
            headless,
            records,
            render_free,
            tooling,
            macos_lint,
            inputs: BTreeMap::new(),
        }
    }
}

#[cfg(test)]
mod tests;
