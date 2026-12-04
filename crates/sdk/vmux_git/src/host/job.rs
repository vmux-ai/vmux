use std::path::PathBuf;

use bevy_ecs::prelude::Component;

use crate::event::GitCatalog;
use crate::host::repository::DiffSource;

#[derive(Component, Default)]
pub(super) struct GitReadJob;

#[derive(Component, Default)]
pub(super) struct GitForegroundRead;

#[derive(Clone, Component)]
#[require(GitReadJob)]
pub(super) struct RepositoryJob {
    pub(super) path: PathBuf,
    pub(super) refresh_catalogs: bool,
    pub(super) revision: u64,
}

#[derive(Clone, Component)]
#[require(GitReadJob)]
pub(super) struct CatalogJob {
    pub(super) catalog: GitCatalog,
    pub(super) current_branch: String,
    pub(super) offset: usize,
    pub(super) limit: usize,
    pub(super) revision: u32,
    pub(super) generation: u64,
}

#[derive(Clone, Component)]
#[require(GitReadJob)]
pub(super) struct DiffJob {
    pub(super) path: PathBuf,
    pub(super) scope: DiffScope,
    pub(super) branch_paths: Vec<Vec<u8>>,
    pub(super) cached_source: Option<DiffSource>,
    pub(super) branch_source: PathBuf,
    pub(super) branch_merge_base: String,
    pub(super) branch_top_line: u32,
    pub(super) branch_has_more: bool,
    pub(super) generation: u64,
    pub(super) top_line: u32,
    pub(super) rows: u32,
    pub(super) content: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum DiffScopeKind {
    File,
    Branch,
    Commit,
    Stash,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct DiffScope {
    pub(super) kind: DiffScopeKind,
    pub(super) reference: String,
}

impl DiffScope {
    pub(super) fn file() -> Self {
        Self {
            kind: DiffScopeKind::File,
            reference: String::new(),
        }
    }

    pub(super) fn branch(reference: String) -> Self {
        Self {
            kind: DiffScopeKind::Branch,
            reference,
        }
    }

    pub(super) fn commit(reference: String) -> Self {
        Self {
            kind: DiffScopeKind::Commit,
            reference,
        }
    }

    pub(super) fn stash(reference: String) -> Self {
        Self {
            kind: DiffScopeKind::Stash,
            reference,
        }
    }

    pub(super) fn is_file(&self) -> bool {
        self.kind == DiffScopeKind::File
    }

    pub(super) fn is_branch(&self) -> bool {
        self.kind == DiffScopeKind::Branch
    }

    pub(super) fn branch_reference(&self) -> Option<&str> {
        self.is_branch().then_some(self.reference.as_str())
    }
}

#[derive(Clone, Component)]
#[require(GitReadJob)]
pub(super) struct BranchFilesJob {
    pub(super) reference: String,
    pub(super) generation: u64,
}

#[derive(Clone, Component)]
pub(super) struct StageJob {
    pub(super) path: PathBuf,
}

#[derive(Clone, Component)]
pub(super) struct UnstageJob {
    pub(super) path: PathBuf,
}

#[derive(Clone, Component)]
pub(super) struct DiscardJob {
    pub(super) path: PathBuf,
}

#[derive(Clone, Component)]
pub(super) struct CommitJob {
    pub(super) path: PathBuf,
    pub(super) message: String,
}

#[derive(Clone, Component)]
pub(super) struct FetchJob {
    pub(super) path: PathBuf,
}

#[derive(Clone, Component)]
pub(super) struct PullJob {
    pub(super) path: PathBuf,
}

#[derive(Clone, Component)]
pub(super) struct PushJob {
    pub(super) path: PathBuf,
}

#[derive(Clone, Component)]
pub(super) struct StageAllJob {
    pub(super) path: PathBuf,
}

#[derive(Clone, Component)]
pub(super) struct HunkJob {
    pub(super) path: PathBuf,
    pub(super) hunk: u32,
    pub(super) accept: bool,
}

#[derive(Clone, Component)]
pub(super) struct AmendJob;

#[derive(Clone, Component)]
pub(super) struct CheckoutCommitJob {
    pub(super) commit: String,
}

#[derive(Clone, Component)]
pub(super) struct CherryPickJob {
    pub(super) commit: String,
}

#[derive(Clone, Component)]
pub(super) struct CreateBranchJob {
    pub(super) branch: String,
    pub(super) start_point: String,
}

#[derive(Clone, Component)]
pub(super) struct DeleteBranchJob {
    pub(super) branch: String,
}

#[derive(Clone, Component)]
pub(super) struct FastForwardJob {
    pub(super) branch: String,
}

#[derive(Clone, Component)]
pub(super) struct MergeJob {
    pub(super) branch: String,
}

#[derive(Clone, Component)]
pub(super) struct RebaseJob {
    pub(super) branch: String,
}

#[derive(Clone, Component)]
pub(super) struct RevertJob {
    pub(super) commit: String,
}

#[derive(Clone, Component)]
pub(super) struct StashDropJob {
    pub(super) reference: String,
}

#[derive(Clone, Component)]
pub(super) struct StashPopJob {
    pub(super) reference: String,
}

#[derive(Clone, Component)]
pub(super) struct StashPushJob;
