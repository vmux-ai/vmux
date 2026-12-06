use std::path::{Path, PathBuf};

use bevy_ecs::prelude::Component;
use vmux_path::GitCheckoutRoot;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct McpWorkspaceRoot {
    pub checkout_root: PathBuf,
    pub primary_root: PathBuf,
}

impl McpWorkspaceRoot {
    pub fn resolve(cwd: &Path) -> Option<Self> {
        let mut current = if cwd.is_file() { cwd.parent()? } else { cwd };
        loop {
            let dot_git = current.join(".git");
            if crate::driver::fs::LocalFs::symlink_metadata(&dot_git).is_ok() {
                let checkout_root = current
                    .canonicalize()
                    .unwrap_or_else(|_| current.to_path_buf());
                let primary_root = GitCheckoutRoot::primary_for_checkout(&checkout_root);
                return Some(Self {
                    checkout_root,
                    primary_root,
                });
            }
            if current.join(".vmux/mcp.ron").is_file()
                || current.join(".vmux/mcp.local.ron").is_file()
            {
                let checkout_root = current
                    .canonicalize()
                    .unwrap_or_else(|_| current.to_path_buf());
                return Some(Self {
                    primary_root: checkout_root.clone(),
                    checkout_root,
                });
            }
            current = current.parent()?;
        }
    }
}
