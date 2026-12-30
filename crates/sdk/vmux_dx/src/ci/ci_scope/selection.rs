use std::collections::{BTreeMap, BTreeSet};

use super::Workspace;
use super::analyze::DependencySet;

pub(super) struct Selection {
    pub(super) desktop_package: Option<String>,
    pub(super) dx_package: Option<String>,
    pub(super) packages: BTreeSet<String>,
    pub(super) lint: BTreeSet<String>,
    pub(super) workspace: bool,
    pub(super) lean: bool,
    pub(super) sdk: bool,
    pub(super) headless: bool,
    pub(super) records: bool,
    pub(super) render_free: bool,
    pub(super) tooling: bool,
    pub(super) macos_lint: bool,
    pub(super) inputs: BTreeMap<String, BTreeSet<String>>,
}

pub(super) struct RustPackages(pub(super) BTreeSet<String>);

impl From<&Selection> for RustPackages {
    fn from(selection: &Selection) -> Self {
        let mut packages = selection.packages.clone();
        if let Some(desktop) = &selection.desktop_package {
            packages.remove(desktop);
        }
        Self(packages)
    }
}

pub(super) struct ScopeArguments(pub(super) String);

impl From<&Selection> for ScopeArguments {
    fn from(selection: &Selection) -> Self {
        if selection.workspace {
            let mut args = String::from("--workspace");
            if let Some(dx) = &selection.dx_package {
                args.push_str(&format!(" --exclude {dx}"));
            }
            if let Some(desktop) = &selection.desktop_package {
                args.push_str(&format!(" --exclude {desktop}"));
            }
            return Self(args);
        }
        let mut args = String::new();
        for package in RustPackages::from(selection).0 {
            if !args.is_empty() {
                args.push(' ');
            }
            args.push_str("-p ");
            args.push_str(&package);
        }
        Self(args)
    }
}

pub(super) struct EmittedScope;

impl From<(&Selection, &Workspace)> for EmittedScope {
    fn from((selection, workspace): (&Selection, &Workspace)) -> Self {
        let packages = RustPackages::from(selection).0;
        let args = ScopeArguments::from(selection).0;
        eprintln!("CI test scope: {args}");
        println!("args={args}");
        print!("lint_args=");
        let mut separator = "";
        for package in &selection.lint {
            print!("{separator}-p {package}");
            separator = " ";
        }
        println!();
        println!("lean={}", selection.lean);
        println!("desktop={}", selection.lean);
        println!("rust={}", selection.workspace || !packages.is_empty());
        println!("sdk={}", selection.sdk);
        println!("headless={}", selection.headless);
        println!("records={}", selection.records);
        println!("render_free={}", selection.render_free);
        println!("tooling={}", selection.tooling);
        println!("macos_lint={}", selection.macos_lint);
        let resolve_paths = |names: &BTreeSet<String>| -> Vec<String> {
            if selection.workspace {
                return vec![
                    "crates/**".into(),
                    "patches/**".into(),
                    "examples/**".into(),
                ];
            }
            let mut paths = BTreeSet::new();
            for package in workspace.packages.iter().chain(&workspace.previous) {
                if names.contains(&package.name) {
                    paths.insert(format!("{}/**", package.directory.display()));
                }
            }
            paths.into_iter().collect()
        };
        let mut paths = BTreeMap::new();
        for (key, names) in &selection.inputs {
            paths.insert(key.clone(), resolve_paths(names));
        }
        if !paths.contains_key("test-rust") {
            paths.insert(
                "test-rust".into(),
                resolve_paths(&DependencySet::from((workspace, packages)).0),
            );
        }
        println!(
            "inputs={}",
            serde_json::to_string(&paths).expect("CI path serialization")
        );
        Self
    }
}
