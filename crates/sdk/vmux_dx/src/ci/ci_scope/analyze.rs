use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::path::{Path, PathBuf};

use super::git::{CargoTreeOutput, GitProbe, HistoricalBlob};
use super::rules;
use super::selection::{RustPackages, Selection};
use super::{FullSelection, PolicyPath, Workspace};
use crate::Result;

pub(super) struct VariantsApplied;

impl TryFrom<(&Workspace, &Path, &mut Selection)> for VariantsApplied {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((workspace, root, selection): (&Workspace, &Path, &mut Selection)) -> Result<Self> {
        if selection.workspace {
            return Ok(Self);
        }
        let packages = RustPackages::from(&*selection).0;
        if !packages.is_empty() {
            let mut args = Vec::new();
            for package in &packages {
                args.extend(["-p", package.as_str()]);
            }
            selection.inputs.insert(
                "test-rust".into(),
                DependencySet::try_from((workspace, root, args.as_slice()))?.0,
            );
        }
        if selection.sdk {
            let mut sdk = DependencySet::try_from((
                workspace,
                root,
                ["--manifest-path", "tests/sdk/core/Cargo.toml"].as_slice(),
            ))?
            .0;
            sdk.extend(
                DependencySet::try_from((
                    workspace,
                    root,
                    ["--manifest-path", "tests/sdk/host/Cargo.toml"].as_slice(),
                ))?
                .0,
            );
            for package in &workspace.config.ci.sdk_core_packages {
                sdk.extend(DependencySet::from((workspace, BTreeSet::from([package.clone()]))).0);
            }
            selection.inputs.insert("test-sdk".into(), sdk);
        }
        let ci = &workspace.config.ci;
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
            selection.inputs.insert(
                "test-features".into(),
                DependencySet::try_from((workspace, root, args.as_slice()))?.0,
            );
        }
        if selection.lean
            && let Some(pkg) = ci.desktop_package.as_deref()
        {
            selection.inputs.insert(
                "test-desktop".into(),
                DependencySet::try_from((workspace, root, ["-p", pkg].as_slice()))?.0,
            );
        }
        if selection.records
            && let Some(pkg) = ci.records_package.as_deref()
        {
            let args = ["-p", pkg, "--no-default-features", "--features", "records"];
            selection.inputs.insert(
                "records".into(),
                DependencySet::try_from((workspace, root, args.as_slice()))?.0,
            );
        }
        if selection.render_free
            && let Some(pkg) = ci.render_free_package.as_deref()
        {
            let args = ["-p", pkg, "--no-default-features"];
            selection.inputs.insert(
                "render-free".into(),
                DependencySet::try_from((workspace, root, args.as_slice()))?.0,
            );
        }
        Ok(Self)
    }
}

pub(super) struct DependencySet(pub(super) BTreeSet<String>);

impl TryFrom<(&Workspace, &Path, &[&str])> for DependencySet {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((workspace, root, args): (&Workspace, &Path, &[&str])) -> Result<Self> {
        let probe = GitProbe::from(root);
        let output = CargoTreeOutput::try_from((&probe, args))?.0;
        let mut names = BTreeSet::new();
        for line in output.lines() {
            let Some(name) = line.split_whitespace().next() else {
                continue;
            };
            if workspace
                .packages
                .iter()
                .any(|package| package.name == name)
            {
                names.insert(name.to_owned());
            }
        }
        if names.is_empty() {
            return Err("Cargo tree returned no owned CI inputs".into());
        }
        loop {
            let before = names.len();
            for package in &workspace.previous {
                if names.contains(&package.name)
                    || workspace.packages.iter().any(|current| {
                        current.directory == package.directory && names.contains(&current.name)
                    })
                {
                    names.extend(Self::from((workspace, package.dependencies.clone())).0);
                }
            }
            if names.len() == before {
                break;
            }
        }
        Ok(Self(names))
    }
}

impl From<(&Workspace, BTreeSet<String>)> for DependencySet {
    fn from((workspace, mut names): (&Workspace, BTreeSet<String>)) -> Self {
        loop {
            let before = names.len();
            for package in workspace.packages.iter().chain(&workspace.previous) {
                if names.contains(&package.name)
                    || workspace.packages.iter().any(|current| {
                        current.directory == package.directory && names.contains(&current.name)
                    })
                {
                    names.insert(package.name.clone());
                    names.extend(package.dependencies.clone());
                }
            }
            if names.len() == before {
                return Self(names);
            }
        }
    }
}

pub(super) struct SelectedScope(pub(super) Selection);

impl TryFrom<(&Workspace, &[PathBuf])> for SelectedScope {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((workspace, files): (&Workspace, &[PathBuf])) -> Result<Self> {
        let mut selected = BTreeSet::new();
        let mut lean = false;
        let mut policy = false;
        let mut sdk = false;
        let dx_pkg = workspace.config.workspace.dx_package.as_deref();
        let dx_dir = workspace.config.workspace.dx_dir.as_deref();
        let desktop_pkg = workspace.config.ci.desktop_package.as_deref();
        for file in files {
            let independent = (file.starts_with("website")
                && !workspace
                    .packages
                    .iter()
                    .any(|package| package.directory.starts_with("website")))
                || (file.starts_with("patches/cargo-packager")
                    && !workspace
                        .packages
                        .iter()
                        .any(|package| package.directory.starts_with("patches/cargo-packager")))
                || (file.starts_with("packages/vmux-js")
                    && !workspace
                        .packages
                        .iter()
                        .any(|package| package.directory.starts_with("packages/vmux-js")));
            let consumer = file.starts_with("tests/sdk/core")
                || file.starts_with("tests/sdk/host")
                || file.starts_with("tests/sdk/pure");
            if PolicyPath::from(file.as_path()).0
                || independent
                || consumer
                || matches!(
                    file.to_str(),
                    Some("docs/architecture.md" | "docs/dx/architecture.md")
                )
            {
                if let (Some(dx_pkg), Some(dx_dir)) = (dx_pkg, dx_dir)
                    && !workspace.packages.iter().any(|package| {
                        package.name == dx_pkg && package.directory == Path::new(dx_dir)
                    })
                {
                    return Err("CI policy inputs require the canonical DX package".into());
                }
                policy = true;
                sdk |= consumer;
                continue;
            }
            let (documentation, auxiliary_workflow, _) =
                <(bool, bool, bool)>::from(rules::PathRule(file));
            if documentation || auxiliary_workflow {
                continue;
            }
            if file != Path::new("crates/sdk/vmux_ecs/src/cli.rs")
                && !file.starts_with("crates/sdk/vmux_ecs/src/cli")
                && workspace
                    .config
                    .ci
                    .framework_dirs
                    .iter()
                    .any(|directory| file.starts_with(directory))
            {
                sdk = true;
            }
            if bool::from(rules::PathRule(file)) {
                return Ok(Self(FullSelection::from(workspace).0));
            }
            let owner = workspace
                .packages
                .iter()
                .chain(&workspace.previous)
                .filter(|package| file.starts_with(&package.directory))
                .max_by_key(|package| package.directory.components().count());
            let Some(owner) = owner else {
                return Err(format!("CI input has no package owner: {}", file.display()).into());
            };
            for package in workspace.packages.iter().chain(&workspace.previous) {
                if package.directory == owner.directory {
                    lean |= desktop_pkg.is_some_and(|name| package.name == name);
                    selected.insert(package.name.clone());
                }
            }
        }
        Ok(Self(
            BuiltSelection::from((workspace, selected, files, lean, sdk, policy)).0,
        ))
    }
}

pub(super) struct MacosLintCheck;

impl TryFrom<(&Path, &str, &[PathBuf], &mut Selection)> for MacosLintCheck {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (root, base, files, selection): (&Path, &str, &[PathBuf], &mut Selection),
    ) -> Result<Self> {
        if selection.macos_lint || selection.workspace {
            selection.macos_lint = true;
            return Ok(Self);
        }
        for file in files {
            let (documentation, auxiliary_workflow, macos_path) =
                <(bool, bool, bool)>::from(rules::PathRule(file));
            if documentation || PolicyPath::from(file.as_path()).0 || auxiliary_workflow {
                continue;
            }
            if macos_path {
                selection.macos_lint = true;
                return Ok(Self);
            }
            let current = root.join(file);
            if current.is_file() {
                let bytes = Vec::<u8>::try_from(vmux_path::BoundedSymlink(
                    current.as_ref(),
                    64 * 1024 * 1024,
                ))?;
                if bool::from(rules::SourceBytes(&bytes)) {
                    selection.macos_lint = true;
                    return Ok(Self);
                }
            }
            let probe = GitProbe::from(root);
            if let Some(previous) =
                HistoricalBlob::try_from((&probe, base, file.as_path(), false))?.0
                && bool::from(rules::SourceBytes(&previous))
            {
                selection.macos_lint = true;
                return Ok(Self);
            }
        }
        Ok(Self)
    }
}

struct BuiltSelection(Selection);

impl From<(&Workspace, BTreeSet<String>, &[PathBuf], bool, bool, bool)> for BuiltSelection {
    fn from(
        (workspace, mut selected, files, lean, mut sdk, policy): (
            &Workspace,
            BTreeSet<String>,
            &[PathBuf],
            bool,
            bool,
            bool,
        ),
    ) -> Self {
        selected.retain(|name| {
            workspace
                .packages
                .iter()
                .any(|package| package.name == *name)
        });
        let ci = &workspace.config.ci;
        let ws = &workspace.config.workspace;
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
                    && !PolicyPath::from(file.as_path()).0
            });
        let (mut packages, mut lint) = (BTreeSet::new(), BTreeSet::new());
        if policy && let Some(dx_pkg) = dx_pkg {
            selected.insert(dx_pkg.into());
        }
        for package in &workspace.packages {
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
            || files
                .iter()
                .any(|file| <(bool, bool, bool)>::from(rules::PathRule(file)).2);
        Self(Selection {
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
        })
    }
}
