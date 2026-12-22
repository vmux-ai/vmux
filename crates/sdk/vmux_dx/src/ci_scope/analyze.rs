use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::git::GitProbe;
use super::rules;
use super::selection::Selection;
use super::{Scope, Workspace};
use crate::Result;

pub(super) struct ScopeVariants<'a>(pub(super) &'a Workspace);

impl ScopeVariants<'_> {
    pub(super) fn collect(&self, root: &Path, selection: &mut Selection) -> Result<()> {
        if selection.workspace {
            return Ok(());
        }
        let closure = DependencyClosure(self.0);
        let packages = selection.rust_packages();
        if !packages.is_empty() {
            let mut args = Vec::new();
            for package in &packages {
                args.extend(["-p", package.as_str()]);
            }
            selection
                .inputs
                .insert("test-rust".into(), closure.tree(root, &args)?);
        }
        if selection.sdk {
            let mut sdk = closure.tree(root, &["--manifest-path", "tests/sdk/core/Cargo.toml"])?;
            sdk.extend(closure.tree(root, &["--manifest-path", "tests/sdk/host/Cargo.toml"])?);
            for package in &self.0.config.ci.sdk_core_packages {
                sdk.extend(closure.dependencies(BTreeSet::from([package.clone()])));
            }
            selection.inputs.insert("test-sdk".into(), sdk);
        }
        let ci = &self.0.config.ci;
        if selection.headless
            && let Some(pkg) = ci.headless_package.as_deref()
        {
            let args = [
                "-p",
                pkg,
                "--no-default-features",
                "--features",
                "daemon,mcp",
            ];
            selection
                .inputs
                .insert("test-features".into(), closure.tree(root, &args)?);
        }
        if selection.lean
            && let Some(pkg) = ci.desktop_package.as_deref()
        {
            selection
                .inputs
                .insert("test-desktop".into(), closure.tree(root, &["-p", pkg])?);
        }
        if selection.records
            && let Some(pkg) = ci.records_package.as_deref()
        {
            let args = [
                "-p",
                pkg,
                "--no-default-features",
                "--features",
                "store,records",
            ];
            selection
                .inputs
                .insert("records".into(), closure.tree(root, &args)?);
        }
        if selection.render_free
            && let Some(pkg) = ci.render_free_package.as_deref()
        {
            let args = ["-p", pkg, "--no-default-features"];
            selection
                .inputs
                .insert("render-free".into(), closure.tree(root, &args)?);
        }
        Ok(())
    }

    pub(super) fn dependencies(&self, names: BTreeSet<String>) -> BTreeSet<String> {
        DependencyClosure(self.0).dependencies(names)
    }
}

struct DependencyClosure<'a>(&'a Workspace);

impl DependencyClosure<'_> {
    fn tree(&self, root: &Path, args: &[&str]) -> Result<BTreeSet<String>> {
        let output = GitProbe::new(root).cargo_tree(args)?;
        let mut names = BTreeSet::new();
        for line in output.lines() {
            let Some(name) = line.split_whitespace().next() else {
                continue;
            };
            if self.0.packages.iter().any(|package| package.name == name) {
                names.insert(name.to_owned());
            }
        }
        if names.is_empty() {
            return Err("Cargo tree returned no owned CI inputs".into());
        }
        loop {
            let before = names.len();
            for package in &self.0.previous {
                if names.contains(&package.name)
                    || self.0.packages.iter().any(|current| {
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

    fn dependencies(&self, mut names: BTreeSet<String>) -> BTreeSet<String> {
        loop {
            let before = names.len();
            for package in self.0.packages.iter().chain(&self.0.previous) {
                if names.contains(&package.name)
                    || self.0.packages.iter().any(|current| {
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
}

pub(super) struct ScopeAnalyzer<'a>(pub(super) &'a Workspace);

impl ScopeAnalyzer<'_> {
    pub(super) fn macos_lint(
        &self,
        root: &Path,
        base: &str,
        files: &[PathBuf],
        selection: &mut Selection,
    ) -> Result<()> {
        MacosLintProbe(root).check(base, files, selection)
    }

    pub(super) fn select(&self, files: &[PathBuf]) -> Result<Selection> {
        let mut selected = BTreeSet::new();
        let mut lean = false;
        let mut policy = false;
        let mut sdk = false;
        let dx_pkg = self.0.config.workspace.dx_package.as_deref();
        let dx_dir = self.0.config.workspace.dx_dir.as_deref();
        let desktop_pkg = self.0.config.ci.desktop_package.as_deref();
        for file in files {
            let independent =
                (file.starts_with("website")
                    && !self
                        .0
                        .packages
                        .iter()
                        .any(|package| package.directory.starts_with("website")))
                    || (file.starts_with("patches/cargo-packager")
                        && !self.0.packages.iter().any(|package| {
                            package.directory.starts_with("patches/cargo-packager")
                        }))
                    || (file.starts_with("packages/vmux-js")
                        && !self
                            .0
                            .packages
                            .iter()
                            .any(|package| package.directory.starts_with("packages/vmux-js")));
            let consumer = file.starts_with("tests/sdk/core")
                || file.starts_with("tests/sdk/host")
                || file.starts_with("tests/sdk/pure");
            if Scope::policy(file)
                || independent
                || consumer
                || matches!(
                    file.to_str(),
                    Some("docs/architecture.md" | "docs/dx/architecture.md")
                )
            {
                if let (Some(dx_pkg), Some(dx_dir)) = (dx_pkg, dx_dir)
                    && !self.0.packages.iter().any(|package| {
                        package.name == dx_pkg && package.directory == Path::new(dx_dir)
                    })
                {
                    return Err("CI policy inputs require the canonical DX package".into());
                }
                policy = true;
                sdk |= consumer;
                continue;
            }
            if rules::PathRule(file).documentation() || rules::PathRule(file).auxiliary_workflow() {
                continue;
            }
            sdk |= rules::PathRule(file).framework(&self.0.config.ci.framework_dirs);
            if rules::PathRule(file).global() {
                return Ok(self.0.full());
            }
            let owner = self
                .0
                .packages
                .iter()
                .chain(&self.0.previous)
                .filter(|package| file.starts_with(&package.directory))
                .max_by_key(|package| package.directory.components().count());
            let Some(owner) = owner else {
                return Err(format!("CI input has no package owner: {}", file.display()).into());
            };
            for package in self.0.packages.iter().chain(&self.0.previous) {
                if package.directory == owner.directory {
                    lean |= desktop_pkg.is_some_and(|name| package.name == name);
                    selected.insert(package.name.clone());
                }
            }
        }
        Ok(ScopeSelection(self.0).build(selected, files, lean, sdk, policy))
    }
}

struct MacosLintProbe<'a>(&'a Path);

impl MacosLintProbe<'_> {
    fn check(&self, base: &str, files: &[PathBuf], selection: &mut Selection) -> Result<()> {
        if selection.macos_lint || selection.workspace {
            selection.macos_lint = true;
            return Ok(());
        }
        for file in files {
            if rules::PathRule(file).documentation()
                || Scope::policy(file)
                || rules::PathRule(file).auxiliary_workflow()
            {
                continue;
            }
            if rules::PathRule(file).macos_path() {
                selection.macos_lint = true;
                return Ok(());
            }
            let current = self.0.join(file);
            if current.is_file() {
                let bytes =
                    vmux_path::BoundedFile::read_following_symlinks(&current, 64 * 1024 * 1024)?;
                if rules::SourceBytes(&bytes).mentions_macos_cfg() {
                    selection.macos_lint = true;
                    return Ok(());
                }
            }
            if let Some(previous) = GitProbe::new(self.0).historical_blob(base, file, false)?
                && rules::SourceBytes(&previous).mentions_macos_cfg()
            {
                selection.macos_lint = true;
                return Ok(());
            }
        }
        Ok(())
    }
}

struct ScopeSelection<'a>(&'a Workspace);

impl ScopeSelection<'_> {
    fn build(
        &self,
        mut selected: BTreeSet<String>,
        files: &[PathBuf],
        lean: bool,
        mut sdk: bool,
        policy: bool,
    ) -> Selection {
        selected.retain(|name| self.0.packages.iter().any(|package| package.name == *name));
        let ci = &self.0.config.ci;
        let ws = &self.0.config.workspace;
        let desktop_pkg = ci.desktop_package.as_deref();
        let dx_pkg = ws.dx_package.as_deref();
        let cli_pkg = ws.cli_package.as_deref();
        let lean = lean && desktop_pkg.is_some_and(|name| selected.contains(name));
        let tooling = dx_pkg.is_some_and(|name| selected.contains(name))
            || cli_pkg.is_some_and(|name| selected.contains(name));
        let headless = ci
            .headless_package
            .as_deref()
            .is_some_and(|name| selected.contains(name));
        sdk |= headless;
        let render_free = ci
            .render_free_package
            .as_deref()
            .is_some_and(|name| selected.contains(name));
        let records = ci
            .records_package
            .as_deref()
            .is_some_and(|name| selected.contains(name))
            && files.iter().any(|file| {
                file.starts_with("crates/sdk/vmux_ecs")
                    && !file.starts_with("crates/sdk/vmux_ecs/src/cli")
                    && file != Path::new("crates/sdk/vmux_ecs/src/cli.rs")
                    && !Scope::policy(file)
            });
        let (mut packages, mut lint) = (BTreeSet::new(), BTreeSet::new());
        if policy && let Some(dx_pkg) = dx_pkg {
            selected.insert(dx_pkg.into());
        }
        for package in &self.0.packages {
            if selected.contains(&package.name) && dx_pkg != Some(package.name.as_str()) {
                packages.insert(package.name.clone());
            }
            if selected.contains(&package.name) && !package.directory.starts_with("patches") {
                lint.insert(package.name.clone());
            }
        }
        let macos_lint = lean
            || ci
                .native_package
                .as_deref()
                .is_some_and(|name| selected.contains(name))
            || files.iter().any(|file| rules::PathRule(file).macos_path());
        Selection {
            desktop_package: ci.desktop_package.clone(),
            dx_package: ws.dx_package.clone(),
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
