use std::collections::{BTreeMap, BTreeSet};

use super::Workspace;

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

impl Selection {
    pub(super) fn rust_packages(&self) -> BTreeSet<String> {
        let mut packages = self.packages.clone();
        if let Some(desktop) = &self.desktop_package {
            packages.remove(desktop);
        }
        packages
    }

    pub(super) fn arguments(&self) -> String {
        if self.workspace {
            let mut args = String::from("--workspace");
            if let Some(dx) = &self.dx_package {
                args.push_str(&format!(" --exclude {dx}"));
            }
            if let Some(desktop) = &self.desktop_package {
                args.push_str(&format!(" --exclude {desktop}"));
            }
            return args;
        }
        let mut args = String::new();
        for package in self.rust_packages() {
            if !args.is_empty() {
                args.push(' ');
            }
            args.push_str("-p ");
            args.push_str(&package);
        }
        args
    }

    pub(super) fn emit(&self, workspace: &Workspace) {
        let packages = self.rust_packages();
        let args = self.arguments();
        eprintln!("CI test scope: {args}");
        println!("args={args}");
        print!("lint_args=");
        let mut separator = "";
        for package in &self.lint {
            print!("{separator}-p {package}");
            separator = " ";
        }
        println!();
        println!("lean={}", self.lean);
        println!("desktop={}", self.lean);
        println!("rust={}", self.workspace || !packages.is_empty());
        println!("sdk={}", self.sdk);
        println!("headless={}", self.headless);
        println!("records={}", self.records);
        println!("render_free={}", self.render_free);
        println!("tooling={}", self.tooling);
        println!("macos_lint={}", self.macos_lint);
        let resolve_paths = |names: &BTreeSet<String>| -> Vec<String> {
            if self.workspace {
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
        for (key, names) in &self.inputs {
            paths.insert(key.clone(), resolve_paths(names));
        }
        if !paths.contains_key("test-rust") {
            paths.insert(
                "test-rust".into(),
                resolve_paths(&workspace.dependencies(packages)),
            );
        }
        println!(
            "inputs={}",
            serde_json::to_string(&paths).expect("CI path serialization")
        );
    }
}
