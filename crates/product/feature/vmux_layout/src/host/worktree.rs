use std::path::{Path, PathBuf};

use bevy::prelude::*;
use vmux_git::worktree::CheckoutInfo;

use crate::platform::fingerprint::{CheckoutFingerprint, PathFingerprint};
use crate::tab::{Tab, TabWorkspace, TabWorktree};

pub use super::checkout::{
    CancelCheckout, CheckoutFailed, CheckoutPlugin, CheckoutPrepared, CheckoutRecoveryComplete,
    CheckoutTargetRevision, CommitCheckout, CreateBranchCheckout, CreateCheckout, HoldCheckout,
    PreparedCheckout, RecoverCheckouts, ReleaseCheckout, RestoreCheckout, RetainCheckout,
    SelectBranchCheckout,
};
pub(crate) use observation::CheckoutObservation;
pub use observation::{TabDirectoryObservationKind, TabDirectoryObserved};
pub use vmux_job::JobsPlugin;

mod observation;
mod reconcile;
#[cfg(test)]
mod tests;

pub struct WorktreePlugin;

impl Plugin for WorktreePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ManagedWorktreeRoot>()
            .init_resource::<vmux_git::GitRuntime>()
            .add_plugins((
                CheckoutPlugin,
                reconcile::ReconcilePlugin,
                observation::ObservationPlugin,
            ))
            .add_systems(Startup, recover_checkouts);
    }
}

fn recover_checkouts(
    root: Res<ManagedWorktreeRoot>,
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

#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct ManagedWorktreeRoot(pub PathBuf);

impl Default for ManagedWorktreeRoot {
    fn default() -> Self {
        let home = vmux_path::UserHome::current()
            .map(PathBuf::from)
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("/"));
        Self(home.join(".vmux/worktrees"))
    }
}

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
    pub(super) project_dir: String,
    #[reflect(ignore)]
    metadata: TabWorktree,
    #[reflect(ignore)]
    checkout: CheckoutInfo,
    #[reflect(ignore)]
    checkout_fingerprint: CheckoutFingerprint,
    #[reflect(ignore)]
    execution_fingerprint: PathFingerprint,
}

impl TabWorktreeReady {
    pub fn new(
        execution_dir: &Path,
        project_dir: &str,
        metadata: &TabWorktree,
        checkout: &CheckoutInfo,
    ) -> Result<Self, String> {
        let checkout_fingerprint = CheckoutFingerprint::read(checkout)
            .ok_or_else(|| "failed to fingerprint managed worktree".to_string())?;
        let execution_fingerprint = PathFingerprint::read(execution_dir)
            .ok_or_else(|| "failed to fingerprint project directory".to_string())?;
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

impl From<(&TabWorktreeReady, &Tab, &TabWorkspace, &TabWorktree)> for TabWorktreeCurrent {
    fn from(
        (ready, tab, workspace, metadata): (&TabWorktreeReady, &Tab, &TabWorkspace, &TabWorktree),
    ) -> Self {
        Self(
            tab.startup_dir.as_deref() == Some(ready.startup_dir.as_str())
                && workspace.project_dir == ready.project_dir
                && metadata == &ready.metadata
                && CheckoutFingerprint::read(&ready.checkout).as_ref()
                    == Some(&ready.checkout_fingerprint)
                && PathFingerprint::read(Path::new(&ready.startup_dir)).as_ref()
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

#[derive(Component)]
pub struct WorktreeName(pub String);

impl WorktreeName {
    pub fn sanitized(name: &str) -> Self {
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

    pub fn hint(tab_name: &str, project_dir: &Path) -> Self {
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
