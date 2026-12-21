use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::Local;
use bevy_ecs::system::SystemParam;

use crate::platform::{Host, WorkflowPlatform};

const MAX_WORKFLOW_BYTES: u64 = 1024 * 1024;

#[derive(SystemParam)]
pub(super) struct WorkflowFiles<'s> {
    _scope: Local<'s, ()>,
}

impl WorkflowFiles<'_> {
    pub(super) fn list_yaml_files(&self, root: &Path) -> Vec<(String, PathBuf)> {
        Self::list_in_root(root)
    }

    pub(super) fn read_yaml(&self, path: &Path) -> Result<String, String> {
        Self::read_regular_yaml(path)
    }

    pub(super) fn list_in_root(root: &Path) -> Vec<(String, PathBuf)> {
        let mut by_id: BTreeMap<String, PathBuf> = BTreeMap::new();
        for dir in [root.join(".vmux/workflows"), root.join(".github/workflows")] {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
            paths.sort();
            for path in paths {
                if !fs::symlink_metadata(&path)
                    .is_ok_and(|meta| !meta.file_type().is_symlink() && meta.is_file())
                {
                    continue;
                }
                let is_yaml = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    e.eq_ignore_ascii_case("yml") || e.eq_ignore_ascii_case("yaml")
                });
                if !is_yaml {
                    continue;
                }
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    by_id.entry(stem.to_owned()).or_insert(path);
                }
            }
        }
        by_id.into_iter().collect()
    }

    pub(super) fn read_regular_yaml(path: &Path) -> Result<String, String> {
        let metadata = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(format!(
                "Workflow file must be a regular file: {}",
                path.display()
            ));
        }
        if metadata.len() > MAX_WORKFLOW_BYTES {
            return Err(format!("Workflow file exceeds 1 MiB: {}", path.display()));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        Host::apply_regular_read_flags(&mut options);
        let file = options.open(path).map_err(|e| e.to_string())?;
        let opened = file.metadata().map_err(|e| e.to_string())?;
        if !opened.is_file() {
            return Err(format!(
                "Workflow file must be a regular file: {}",
                path.display()
            ));
        }
        if opened.len() > MAX_WORKFLOW_BYTES {
            return Err(format!("Workflow file exceeds 1 MiB: {}", path.display()));
        }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        file.take(MAX_WORKFLOW_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_WORKFLOW_BYTES {
            return Err(format!("Workflow file exceeds 1 MiB: {}", path.display()));
        }
        String::from_utf8(bytes).map_err(|e| e.to_string())
    }
}
