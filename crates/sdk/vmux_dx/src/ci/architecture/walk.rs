use std::path::{Path, PathBuf};

use crate::fs_jobs::ReadDir;

#[derive(Clone, Copy)]
pub(super) enum WorkspaceWalker<'a> {
    Manifests(&'a Path),
    BuildScripts(&'a Path),
    #[cfg(any(feature = "ci-syntax", test))]
    ProductionSources {
        dir: &'a Path,
        skip_build_rs: bool,
    },
}

impl From<WorkspaceWalker<'_>> for Vec<PathBuf> {
    fn from(walker: WorkspaceWalker<'_>) -> Self {
        let mut files = Vec::new();
        match walker {
            WorkspaceWalker::Manifests(root) | WorkspaceWalker::BuildScripts(root) => {
                let target_file = if matches!(walker, WorkspaceWalker::Manifests(_)) {
                    "Cargo.toml"
                } else {
                    "build.rs"
                };
                let mut stack = vec![root.to_path_buf()];
                while let Some(dir) = stack.pop() {
                    let Ok(ReadDir(entries)) = ReadDir::try_from(dir) else {
                        continue;
                    };
                    for entry in entries.into_iter().flatten() {
                        let path = entry.path();
                        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
                            continue;
                        };
                        if path.is_dir() {
                            if !matches!(
                                name,
                                "target" | ".git" | "node_modules" | ".vmux" | "patches" | "lints"
                            ) {
                                stack.push(path);
                            }
                        } else if name == target_file {
                            files.push(path);
                        }
                    }
                }
            }
            #[cfg(any(feature = "ci-syntax", test))]
            WorkspaceWalker::ProductionSources { dir, skip_build_rs } => {
                let mut stack = vec![dir.to_path_buf()];
                while let Some(current) = stack.pop() {
                    let Ok(ReadDir(entries)) = ReadDir::try_from(current) else {
                        continue;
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
                                stack.push(path);
                            }
                            continue;
                        }
                        if name.ends_with(".rs")
                            && !(skip_build_rs && name == "build.rs")
                            && name != "tests.rs"
                            && !name.ends_with("_test.rs")
                            && !name.ends_with("_tests.rs")
                        {
                            files.push(path);
                        }
                    }
                }
            }
        }
        files.sort();
        files
    }
}

#[derive(Clone, Copy)]
pub(super) struct RelativePath<'a>(pub(super) &'a Path, pub(super) &'a Path);

impl From<RelativePath<'_>> for String {
    fn from(RelativePath(root, path): RelativePath<'_>) -> Self {
        path.strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
    }
}
