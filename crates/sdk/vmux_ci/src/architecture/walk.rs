use std::path::{Path, PathBuf};

use vmux_dx::fs_jobs::ReadDir;

pub(super) struct WorkspaceWalker<'a> {
    root: &'a Path,
    files: Vec<PathBuf>,
}

impl<'a> WorkspaceWalker<'a> {
    pub(super) fn new(root: &'a Path) -> Self {
        Self {
            root,
            files: Vec::new(),
        }
    }

    pub(super) fn collect_manifests(mut self) -> Vec<PathBuf> {
        self.walk_named(self.root, "Cargo.toml");
        self.files.sort();
        self.files
    }

    pub(super) fn collect_build_scripts(mut self) -> Vec<PathBuf> {
        self.walk_named(self.root, "build.rs");
        self.files.sort();
        self.files
    }

    #[cfg(any(feature = "ci-syntax", test))]
    pub(super) fn collect_production_sources(
        mut self,
        dir: &Path,
        skip_build_rs: bool,
    ) -> Vec<PathBuf> {
        self.walk_sources(dir, skip_build_rs);
        self.files.sort();
        self.files
    }

    pub(super) fn rel_path(&self, path: &Path) -> String {
        path.strip_prefix(self.root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
    }

    #[cfg(any(feature = "ci-syntax", test))]
    pub(super) fn read_crate_name(manifest_source: &str) -> Option<String> {
        let table = toml::from_str::<toml::Table>(manifest_source).ok()?;
        table
            .get("package")
            .and_then(toml::Value::as_table)
            .and_then(|pkg| pkg.get("name"))
            .and_then(toml::Value::as_str)
            .map(str::to_string)
    }

    fn walk_named(&mut self, dir: &Path, target_file: &str) {
        let Ok(ReadDir(entries)) = ReadDir::try_from(dir.to_path_buf()) else {
            return;
        };
        for entry in entries.into_iter().flatten() {
            let path = entry.path();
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
                self.walk_named(&path, target_file);
            } else if name == target_file {
                self.files.push(path);
            }
        }
    }

    #[cfg(any(feature = "ci-syntax", test))]
    fn walk_sources(&mut self, dir: &Path, skip_build_rs: bool) {
        let Ok(ReadDir(entries)) = ReadDir::try_from(dir.to_path_buf()) else {
            return;
        };
        for entry in entries.into_iter().flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
                continue;
            };
            if path.is_dir() {
                if !matches!(
                    name,
                    "target"
                        | "tests"
                        | "examples"
                        | "benches"
                        | "patches"
                        | "lints"
                        | ".git"
                        | "node_modules"
                        | ".vmux"
                ) {
                    self.walk_sources(&path, skip_build_rs);
                }
                continue;
            }
            if name.ends_with(".rs")
                && !(skip_build_rs && name == "build.rs")
                && name != "tests.rs"
                && !name.ends_with("_test.rs")
                && !name.ends_with("_tests.rs")
            {
                self.files.push(path);
            }
        }
    }
}
