use std::fs::Metadata;
use std::path::{Path, PathBuf};

use vmux_path::GitCheckoutRoot;

use crate::storage::SymlinkTarget;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceRoot {
    pub checkout_root: PathBuf,
    pub primary_root: PathBuf,
}

pub(crate) struct ResolvedWorkspaceRoot(pub(crate) Option<WorkspaceRoot>);

impl From<&Path> for ResolvedWorkspaceRoot {
    fn from(cwd: &Path) -> Self {
        let Some(mut current) = (if cwd.is_file() {
            cwd.parent()
        } else {
            Some(cwd)
        }) else {
            return Self(None);
        };
        loop {
            let dot_git = current.join(".git");
            if Metadata::try_from(SymlinkTarget(&dot_git)).is_ok() {
                let checkout_root = current
                    .canonicalize()
                    .unwrap_or_else(|_| current.to_path_buf());
                let primary_root = GitCheckoutRoot::primary_for_checkout(&checkout_root);
                return Self(Some(WorkspaceRoot {
                    checkout_root,
                    primary_root,
                }));
            }
            if current.join(".vmux/mcp.ron").is_file()
                || current.join(".vmux/mcp.local.ron").is_file()
            {
                let checkout_root = current
                    .canonicalize()
                    .unwrap_or_else(|_| current.to_path_buf());
                return Self(Some(WorkspaceRoot {
                    primary_root: checkout_root.clone(),
                    checkout_root,
                }));
            }
            let Some(parent) = current.parent() else {
                return Self(None);
            };
            current = parent;
        }
    }
}
