use super::OperationSet;
use super::key::{KeyAuthoritySet, KeyCanceled, KeyNamespace, VaultKey, VaultNamespace};
use super::reconcile::{ReconcileCounts, ReconcilePlugin, ReconcileSet};
use crate::driver::vault::{VaultWake, VaultWakeHandle};
use crate::storage::{
    LocalEntry, RecoveryEnvelope, RemoteManifest, VaultLocalState, VaultRepositoryPath, VaultSync,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_tasks::Task;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use vmux_ecs::{Generation, OperationTarget, OperationTargetRevision};
use zeroize::Zeroizing;

pub(super) use inspect::VaultRepoPath;

mod inspect;
mod intake;
mod preflight;
mod publish;
mod stage;
#[cfg(test)]
mod tests;

pub(super) struct SyncPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct SyncSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SyncPhase {
    Intake,
    Preflight,
    Inspect,
    Stage,
    Publish,
}

impl Plugin for SyncPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                SyncPhase::Intake,
                SyncPhase::Preflight,
                SyncPhase::Inspect,
                SyncPhase::Stage,
                SyncPhase::Publish,
            )
                .chain()
                .in_set(SyncSet)
                .after(KeyAuthoritySet)
                .after(ReconcileSet)
                .before(OperationSet),
        )
        .add_plugins((
            ReconcilePlugin,
            intake::IntakePlugin,
            preflight::PreflightPlugin,
            inspect::InspectPlugin,
            stage::StagePlugin,
            publish::PublishPlugin,
        ));
    }
}

#[derive(Component)]
pub(super) struct SyncActive;

#[derive(Component)]
pub(super) struct SyncPendingClaim;

#[derive(Component)]
pub(super) struct RecoveryUnlockRequest(pub(super) String);

#[derive(Component)]
struct RecoveryUnlockMode;

#[derive(Component)]
struct RecoveryDecrypt;

#[derive(Component)]
struct RecoveryStoreKey;

#[derive(Component)]
struct RecoveryDecryptTask(
    Task<
        Result<
            (
                RemoteManifest,
                Zeroizing<Vec<u8>>,
                BTreeMap<String, LocalEntry>,
            ),
            String,
        >,
    >,
);

#[derive(Component)]
struct SyncCanceling;

#[derive(Component)]
struct SyncCheckRepo;

#[derive(Component)]
struct SyncCheckOrigin;

#[derive(Component)]
struct SyncCheckBranch;

#[derive(Component)]
struct SyncAcquireKey;

#[derive(Component)]
struct SyncLoadBaseline;

#[derive(Component)]
struct SyncFetch;

#[derive(Component)]
struct SyncResolveRemoteHead;

#[derive(Component)]
struct SyncVerifyRemoteRef(Vec<String>);

#[derive(Component)]
struct SyncListRemoteRefs;

#[derive(Component)]
struct SyncValidateLog;

#[derive(Component)]
struct SyncValidateManifest;

#[derive(Component)]
struct SyncCheckMergeBase;

#[derive(Component)]
struct SyncResetRemote;

#[derive(Component)]
struct SyncDecodeRemote;

#[derive(Component)]
struct SyncCollectBefore;

#[derive(Component)]
struct SyncAwaitReconcile(Entity);

#[derive(Component)]
struct SyncPersistBaseline;

#[derive(Component)]
struct SyncCollectAfter;

#[derive(Component)]
struct SyncWriteSnapshot;

#[derive(Component)]
struct SyncGitAdd;

#[derive(Component)]
struct SyncGitStatus;

#[derive(Component)]
struct SyncGitCommit;

#[derive(Component)]
struct SyncPush;

#[derive(Component)]
struct SyncWriteLocalState;

#[derive(Component)]
struct SyncManifest(RemoteManifest);

#[derive(Component)]
struct SyncBranch(String);

#[derive(Component)]
pub(super) struct SyncRemoteBranch(pub(super) String);

#[derive(Component)]
struct SyncKeyRequest(Entity);

#[derive(Component)]
struct SyncKeyError(String);

#[derive(Component)]
struct SyncKeyLoan {
    key: Zeroizing<Vec<u8>>,
    owner: Option<Entity>,
    generation: Option<u64>,
}

#[derive(Component)]
struct SyncBaseline(BTreeMap<String, LocalEntry>);

#[derive(Component)]
struct SyncRemoteFiles(BTreeMap<String, LocalEntry>);

#[derive(Component)]
struct SyncLocalFiles(BTreeMap<String, LocalEntry>);

#[derive(Component)]
struct SyncOutcome(ReconcileCounts);

#[derive(Component)]
struct PushAttempt(u8);

#[derive(Component)]
struct ManifestReadTask(Task<Result<RemoteManifest, String>>);

#[derive(Component)]
struct RecoveryCheckTask(Task<bool>);

impl RecoveryCheckTask {
    fn spawn(wake: &VaultWake, repository: PathBuf) -> Self {
        Self(VaultWakeHandle(wake).spawn(move || {
            RecoveryEnvelope::read(&repository).is_ok_and(|envelope| envelope.is_some())
        }))
    }
}

#[derive(Component)]
struct BaselineReadTask(Task<Result<BTreeMap<String, LocalEntry>, String>>);

#[derive(Component)]
struct SnapshotLoadTask(Task<Result<BTreeMap<String, LocalEntry>, String>>);

#[derive(Component)]
struct CollectFilesTask(Task<Result<BTreeMap<String, LocalEntry>, String>>);

impl CollectFilesTask {
    fn spawn(wake: &VaultWake, root: PathBuf) -> Self {
        Self(VaultWakeHandle(wake).spawn(move || VaultSync::collect(&root)))
    }
}

#[derive(Component)]
struct SnapshotWriteTask(Task<Result<(), String>>);

impl SnapshotWriteTask {
    fn spawn(
        wake: &VaultWake,
        repository: PathBuf,
        vault_id: String,
        key: Zeroizing<Vec<u8>>,
        files: BTreeMap<String, LocalEntry>,
        remote: BTreeMap<String, LocalEntry>,
    ) -> Self {
        Self(VaultWakeHandle(wake).spawn(move || {
            VaultRepositoryPath::at(&repository).write_encrypted_snapshot(
                &vault_id,
                &key,
                &files,
                Some(&remote),
            )
        }))
    }
}

#[derive(Component)]
struct LocalStateWriteTask(Task<Result<(), String>>);

impl LocalStateWriteTask {
    fn spawn(wake: &VaultWake, root: PathBuf, repository: PathBuf) -> Self {
        Self(VaultWakeHandle(wake).spawn(move || VaultLocalState::write(&root, &repository)))
    }
}

#[derive(SystemParam)]
struct SyncValidity<'w, 's> {
    namespaces: Query<'w, 's, &'static Generation<VaultNamespace>, With<KeyNamespace>>,
    keys: Query<'w, 's, &'static Generation<VaultKey>, With<VaultKey>>,
}

impl SyncValidity<'_, '_> {
    fn valid(
        &self,
        target: &OperationTarget,
        accepted: &OperationTargetRevision,
        canceled: Option<&KeyCanceled>,
        loan: Option<&SyncKeyLoan>,
    ) -> bool {
        if canceled.is_some_and(|flag| flag.0.load(Ordering::Acquire)) {
            return false;
        }
        let Ok(generation) = self.namespaces.get(target.entity()) else {
            return false;
        };
        if generation.value != accepted.0 {
            return false;
        }
        if let Some(loan) = loan
            && let (Some(owner), Some(expected)) = (loan.owner, loan.generation)
            && !self
                .keys
                .get(owner)
                .is_ok_and(|current| current.value == expected)
        {
            return false;
        }
        true
    }
}
