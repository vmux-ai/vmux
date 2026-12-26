use super::OperationSet;
use super::key::KeyAuthoritySet;
use super::process::VaultWake;
use super::reconcile::{ReconcileCounts, ReconcilePlugin, ReconcileSet};
use crate::storage::{LocalEntry, RemoteManifest};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_tasks::{IoTaskPool, Task};
use std::collections::BTreeMap;
use vmux_ecs::JobWake;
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
                .before(OperationSet)
                .run_if(
                    any_with_component::<super::ReadyVaultOperation>
                        .or_else(any_with_component::<SyncActive>),
                ),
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

impl<
    F: FnOnce() -> Result<
            (
                RemoteManifest,
                Zeroizing<Vec<u8>>,
                BTreeMap<String, LocalEntry>,
            ),
            String,
        > + Send
        + 'static,
> From<(&VaultWake, Option<&JobWake>, F)> for RecoveryDecryptTask
{
    fn from((wake, job_wake, work): (&VaultWake, Option<&JobWake>, F)) -> Self {
        let wake = wake.0.clone().or_else(|| job_wake.map(|w| w.0.clone()));
        Self(IoTaskPool::get().spawn(async move {
            let result = work();
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        }))
    }
}

#[derive(Component)]
struct SyncCanceling;

#[derive(QueryData)]
#[query_data(mutable)]
struct SyncGitTask {
    entity: Entity,
    wake: &'static VaultWake,
    canceling: Has<SyncCanceling>,
    task: &'static mut super::process::GitProcessTask,
}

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

impl<F: FnOnce() -> Result<RemoteManifest, String> + Send + 'static>
    From<(&VaultWake, Option<&JobWake>, F)> for ManifestReadTask
{
    fn from((wake, job_wake, work): (&VaultWake, Option<&JobWake>, F)) -> Self {
        let wake = wake.0.clone().or_else(|| job_wake.map(|w| w.0.clone()));
        Self(IoTaskPool::get().spawn(async move {
            let result = work();
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        }))
    }
}

#[derive(Component)]
struct RecoveryCheckTask(Task<bool>);

impl<F: FnOnce() -> bool + Send + 'static> From<(&VaultWake, Option<&JobWake>, F)>
    for RecoveryCheckTask
{
    fn from((wake, job_wake, work): (&VaultWake, Option<&JobWake>, F)) -> Self {
        let wake = wake.0.clone().or_else(|| job_wake.map(|w| w.0.clone()));
        Self(IoTaskPool::get().spawn(async move {
            let result = work();
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        }))
    }
}

#[derive(Component)]
struct BaselineReadTask(Task<Result<BTreeMap<String, LocalEntry>, String>>);

impl<F: FnOnce() -> Result<BTreeMap<String, LocalEntry>, String> + Send + 'static>
    From<(&VaultWake, Option<&JobWake>, F)> for BaselineReadTask
{
    fn from((wake, job_wake, work): (&VaultWake, Option<&JobWake>, F)) -> Self {
        let wake = wake.0.clone().or_else(|| job_wake.map(|w| w.0.clone()));
        Self(IoTaskPool::get().spawn(async move {
            let result = work();
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        }))
    }
}

#[derive(Component)]
struct SnapshotLoadTask(Task<Result<BTreeMap<String, LocalEntry>, String>>);

impl<F: FnOnce() -> Result<BTreeMap<String, LocalEntry>, String> + Send + 'static>
    From<(&VaultWake, Option<&JobWake>, F)> for SnapshotLoadTask
{
    fn from((wake, job_wake, work): (&VaultWake, Option<&JobWake>, F)) -> Self {
        let wake = wake.0.clone().or_else(|| job_wake.map(|w| w.0.clone()));
        Self(IoTaskPool::get().spawn(async move {
            let result = work();
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        }))
    }
}

#[derive(Component)]
struct CollectFilesTask(Task<Result<BTreeMap<String, LocalEntry>, String>>);

impl<F: FnOnce() -> Result<BTreeMap<String, LocalEntry>, String> + Send + 'static>
    From<(&VaultWake, Option<&JobWake>, F)> for CollectFilesTask
{
    fn from((wake, job_wake, work): (&VaultWake, Option<&JobWake>, F)) -> Self {
        let wake = wake.0.clone().or_else(|| job_wake.map(|w| w.0.clone()));
        Self(IoTaskPool::get().spawn(async move {
            let result = work();
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        }))
    }
}

#[derive(Component)]
struct SnapshotWriteTask(Task<Result<(), String>>);

impl<F: FnOnce() -> Result<(), String> + Send + 'static> From<(&VaultWake, Option<&JobWake>, F)>
    for SnapshotWriteTask
{
    fn from((wake, job_wake, work): (&VaultWake, Option<&JobWake>, F)) -> Self {
        let wake = wake.0.clone().or_else(|| job_wake.map(|w| w.0.clone()));
        Self(IoTaskPool::get().spawn(async move {
            let result = work();
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        }))
    }
}

#[derive(Component)]
struct LocalStateWriteTask(Task<Result<(), String>>);

impl<F: FnOnce() -> Result<(), String> + Send + 'static> From<(&VaultWake, Option<&JobWake>, F)>
    for LocalStateWriteTask
{
    fn from((wake, job_wake, work): (&VaultWake, Option<&JobWake>, F)) -> Self {
        let wake = wake.0.clone().or_else(|| job_wake.map(|w| w.0.clone()));
        Self(IoTaskPool::get().spawn(async move {
            let result = work();
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        }))
    }
}
