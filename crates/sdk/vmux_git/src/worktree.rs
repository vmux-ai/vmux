use std::env;
use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;

pub use crate::core::worktree::{
    BaseRef, BranchChange, BranchHolder, CheckoutInfo, InitCheckout, InitialSnapshot,
    LinkedCheckout, LinkedRepoRoot, LinkedWorkspaceError, RepoInfo, RepoLabel, RepoName,
    ValidatedLinkedWorkspace, WorktreeCommand, WorktreeInfo, WorktreeRegistration,
};
use fingerprint::{CheckoutFingerprint, PathFingerprint};

pub use checkout::{
    CancelCheckout, CheckoutFailed, CheckoutPlugin, CheckoutPrepared, CheckoutRecoveryComplete,
    CheckoutTargetRevision, CommitCheckout, CreateBranchCheckout, CreateCheckout, HoldCheckout,
    PreparedCheckout, RecoverCheckouts, ReleaseCheckout, RestoreCheckout, RetainCheckout,
    SelectBranchCheckout,
};
pub use vmux_job::JobsPlugin;

mod checkout;
pub mod fingerprint;
pub mod io;

pub struct CheckoutRecoveryPlugin;

impl Plugin for CheckoutRecoveryPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<crate::Runtime>()
            .add_plugins(CheckoutPlugin)
            .add_systems(Startup, recover_checkouts);
        if app
            .world_mut()
            .query_filtered::<Entity, With<ManagedWorktreeRoot>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Managed worktree root"),
                ManagedWorktreeRoot::default(),
            ));
        }
    }
}

fn recover_checkouts(
    root: Single<&ManagedWorktreeRoot>,
    mut requests: MessageWriter<RecoverCheckouts>,
    mut commands: Commands,
) {
    let operation = commands
        .spawn((
            Name::new("Managed checkout journal recovery"),
            vmux_ecs::OperationBundle::try_new("checkout.recovery")
                .expect("fixed checkout recovery kind"),
        ))
        .id();
    requests.write(RecoverCheckouts {
        operation,
        managed_root: root.0.clone(),
    });
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ManagedWorktreeRoot(pub PathBuf);

impl Default for ManagedWorktreeRoot {
    fn default() -> Self {
        let home = vmux_path::UserHome::try_from(())
            .ok()
            .map(PathBuf::from)
            .or_else(|| env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("/"));
        Self(home.join(".vmux/worktrees"))
    }
}

#[derive(Component, Reflect, Default, Clone, Debug, PartialEq, Eq)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::tab"]
pub struct TabWorkspace {
    pub project_dir: String,
}

#[derive(Component, Reflect, Default, Clone, Debug, PartialEq, Eq)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::tab"]
pub struct TabWorktree {
    pub repo_root: String,
    #[reflect(default)]
    pub checkout_dir: String,
    pub branch: String,
    pub base_ref: String,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct TabWorktreeUnavailable {
    pub message: String,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CheckoutWorkDirectory(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorktreeFingerprintError {
    Checkout,
    Execution,
}

impl fmt::Display for WorktreeFingerprintError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Checkout => formatter.write_str("failed to fingerprint managed worktree"),
            Self::Execution => formatter.write_str("failed to fingerprint project directory"),
        }
    }
}

impl Error for WorktreeFingerprintError {}

#[derive(Clone, Debug)]
pub struct TabWorktreeActivation {
    pub execution_dir: PathBuf,
    pub metadata: TabWorktree,
    pub ready: TabWorktreeReady,
}

#[derive(Component, Clone, Debug, Reflect)]
#[reflect(from_reflect = false)]
pub struct TabWorktreeReady {
    startup_dir: String,
    pub project_dir: String,
    #[reflect(ignore)]
    metadata: TabWorktree,
    #[reflect(ignore)]
    checkout: CheckoutInfo,
    #[reflect(ignore)]
    checkout_fingerprint: CheckoutFingerprint,
    #[reflect(ignore)]
    execution_fingerprint: PathFingerprint,
}

impl TryFrom<(&Path, &str, &TabWorktree, &CheckoutInfo)> for TabWorktreeReady {
    type Error = WorktreeFingerprintError;

    fn try_from(
        (execution_dir, project_dir, metadata, checkout): (
            &Path,
            &str,
            &TabWorktree,
            &CheckoutInfo,
        ),
    ) -> Result<Self, Self::Error> {
        let checkout_fingerprint = CheckoutFingerprint::try_from(checkout)
            .map_err(|()| WorktreeFingerprintError::Checkout)?;
        let execution_fingerprint = PathFingerprint::try_from(execution_dir)
            .ok()
            .ok_or(WorktreeFingerprintError::Execution)?;
        Ok(Self {
            startup_dir: execution_dir.to_string_lossy().into_owned(),
            project_dir: project_dir.to_string(),
            metadata: metadata.clone(),
            checkout: checkout.clone(),
            checkout_fingerprint,
            execution_fingerprint,
        })
    }
}

pub struct TabWorktreeCurrent(pub bool);

impl From<(&TabWorktreeReady, Option<&str>, &TabWorkspace, &TabWorktree)> for TabWorktreeCurrent {
    fn from(
        (ready, startup_dir, workspace, metadata): (
            &TabWorktreeReady,
            Option<&str>,
            &TabWorkspace,
            &TabWorktree,
        ),
    ) -> Self {
        Self(
            startup_dir == Some(ready.startup_dir.as_str())
                && workspace.project_dir == ready.project_dir
                && metadata == &ready.metadata
                && CheckoutFingerprint::try_from(&ready.checkout).ok().as_ref()
                    == Some(&ready.checkout_fingerprint)
                && PathFingerprint::try_from(Path::new(&ready.startup_dir))
                    .ok()
                    .as_ref()
                    == Some(&ready.execution_fingerprint),
        )
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct TabWorktreePending;

#[derive(Component, Clone, Copy)]
pub struct PageOpenWaitForWorktree {
    pub tab: Entity,
}

#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TabDirectoryRebindSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabDirectoryObservationKind {
    Read,
    Edit,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TabDirectoryObserved {
    pub tab: Entity,
    pub path: PathBuf,
    pub kind: TabDirectoryObservationKind,
}

#[derive(Component)]
pub struct WorktreeName(pub String);

impl From<&str> for WorktreeName {
    fn from(name: &str) -> Self {
        let mut slug = String::new();
        let mut previous_dash = false;
        for character in name.trim().chars() {
            if character.is_ascii_alphanumeric() {
                slug.push(character.to_ascii_lowercase());
                previous_dash = false;
            } else if !previous_dash {
                slug.push('-');
                previous_dash = true;
            }
        }
        let slug = slug.trim_matches('-').to_string();
        Self(if slug.is_empty() {
            "task".to_string()
        } else {
            slug
        })
    }
}

impl From<(&str, &Path)> for WorktreeName {
    fn from((tab_name, project_dir): (&str, &Path)) -> Self {
        Self(if GeneratedTabName::from(tab_name).0 {
            project_dir
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| !name.is_empty())
                .unwrap_or("task")
                .to_string()
        } else {
            tab_name.to_string()
        })
    }
}

pub struct GeneratedTabName(pub bool);

impl From<&str> for GeneratedTabName {
    fn from(name: &str) -> Self {
        Self(
            name.is_empty()
                || name.strip_prefix("Tab ").is_some_and(|suffix| {
                    !suffix.is_empty() && suffix.chars().all(|character| character.is_ascii_digit())
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::component::StorageType;
    use bevy_ecs::prelude::*;

    #[test]
    fn tab_worktree_pending_uses_sparse_set_storage() {
        let mut world = World::new();
        let id = world.register_component::<super::TabWorktreePending>();
        assert_eq!(
            world.components().get_info(id).unwrap().storage_type(),
            StorageType::SparseSet
        );
    }
}
