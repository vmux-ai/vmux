use std::path::{Path, PathBuf};

use vmux_path::GitCheckoutRoot;
use vmux_tool::io::LocalFs;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceRoot {
    pub checkout_root: PathBuf,
    pub primary_root: PathBuf,
}

impl WorkspaceRoot {
    pub fn resolve(cwd: &Path) -> Option<Self> {
        let mut current = if cwd.is_file() { cwd.parent()? } else { cwd };
        loop {
            let dot_git = current.join(".git");
            if LocalFs(&dot_git).symlink_metadata().is_ok() {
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
