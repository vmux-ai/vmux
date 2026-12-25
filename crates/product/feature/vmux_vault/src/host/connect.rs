use super::OperationSet;
use super::key::{KeyAuthoritySet, KeyCanceled, KeyNamespace, VaultKey, VaultNamespace};
use super::process::{RepoClaim, VaultOperationOutcome};
use super::sync::SyncSet;
use crate::storage::{LocalEntry, RemoteManifest, RepositoryVisibility};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::system::SystemParam;
use bevy_tasks::Task;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use vmux_ecs::{Generation, OperationTarget, OperationTargetRevision};
use vmux_window::dialog::{NativeDialogPlugin, NativeDialogSet};
use zeroize::Zeroizing;

mod bootstrap;
mod finalize;
mod hydrate;
mod inspect;
mod intake;
mod prepare;
mod publish;
mod transport;

pub(super) struct ConnectionPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ConnectionSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ConnectPhase {
    Intake,
    Prepare,
    Transport,
    Inspect,
    Hydrate,
    Bootstrap,
    Publish,
    Finalize,
}

impl Plugin for ConnectionPlugin {
    fn build(&self, app: &mut App) {
        if !app
            .world()
            .contains_resource::<crate::platform::VaultEnvConfig>()
        {
            app.insert_resource(
                <crate::platform::Platform as crate::platform::VaultPlatform>::read_env_config(),
            );
        }
        app.add_plugins(NativeDialogPlugin)
            .configure_sets(
                Update,
                (
                    ConnectPhase::Intake,
                    ConnectPhase::Prepare,
                    ConnectPhase::Transport,
                    ConnectPhase::Inspect,
                    ConnectPhase::Hydrate,
                    ConnectPhase::Bootstrap,
                    ConnectPhase::Publish,
                    ConnectPhase::Finalize,
                )
                    .chain()
                    .in_set(ConnectionSet)
                    .after(NativeDialogSet::Collect)
                    .after(KeyAuthoritySet)
                    .after(SyncSet)
                    .before(OperationSet)
                    .run_if(
                        any_with_component::<super::ReadyVaultOperation>
                            .or_else(any_with_component::<ConnectActive>),
                    ),
            )
            .add_plugins((
                intake::IntakePlugin,
                prepare::PreparePlugin,
                transport::TransportPlugin,
                inspect::InspectPlugin,
                hydrate::HydratePlugin,
                bootstrap::BootstrapPlugin,
                publish::PublishPlugin,
                finalize::FinalizePlugin,
            ));
    }
}

#[derive(Component)]
pub(super) struct ConnectActive;

#[derive(Component)]
pub(super) struct ConnectPendingClaim;

#[derive(Component)]
struct ConnectCanceling;

#[derive(QueryData)]
#[query_data(mutable)]
struct ConnectGitTask {
    entity: Entity,
    wake: &'static super::process::VaultWake,
    canceling: Has<ConnectCanceling>,
    task: &'static mut super::process::GitProcessTask,
}

#[derive(Component)]
pub(super) struct ConnectCreateMode {
    pub(super) repository: String,
    pub(super) visibility: RepositoryVisibility,
}

#[derive(Component)]
pub(super) struct ConnectRemoteMode(pub(super) String);

#[derive(Component)]
pub(super) struct ConnectFolderMode {
    pub(super) folder: PathBuf,
    pub(super) require_existing: bool,
}

#[derive(Component)]
struct ConnectResultMessage(String);

#[derive(Component)]
struct ConnectFolderTarget(PathBuf);

#[derive(Component)]
struct ConnectRemoteUrl(String);

#[derive(Component)]
struct OriginMutation {
    previous: Option<String>,
    installed: String,
}

#[derive(Component)]
struct ConnectRemoteBranch(String);

#[derive(Component)]
struct ConnectLocalBranch(String);

#[derive(Component)]
struct ConnectVaultId(String);

#[derive(Component)]
struct ConnectLockedRemote;

#[derive(Component)]
struct ConnectAfterInitPush;

#[derive(Component)]
struct ConnectAfterInitGhCreate;

#[derive(Component)]
pub(super) struct ConnectInitOnly;

#[derive(Component)]
struct ConnectCommitMessage(String);

#[derive(Component)]
struct ConnectKeyLoan {
    key: Zeroizing<Vec<u8>>,
    owner: Option<Entity>,
    generation: Option<u64>,
}

#[derive(Component)]
struct ConnectKeyRequest(Entity);

#[derive(Component)]
struct ConnectKeyError(String);

#[derive(Component)]
struct ConnectRemoteFiles(BTreeMap<String, LocalEntry>);

#[derive(Component)]
struct ConnectLocalFiles(BTreeMap<String, LocalEntry>);

#[derive(Component)]
struct ConnectAwaitReconcile(Entity);

#[derive(Component)]
struct ConnectPendingFailure(String);

#[derive(Component)]
struct ConnectFolderCheckBare;

#[derive(Component)]
struct ConnectFolderInitBare;

#[derive(Component)]
struct ConnectEnsureRepo;

#[derive(Component)]
struct ConnectResolveUrl;

#[derive(Component)]
struct ConnectReadPreviousOrigin;

#[derive(Component)]
struct ConnectInstallOrigin;

#[derive(Component)]
struct ConnectFetch;

#[derive(Component)]
struct ConnectSetHead;

#[derive(Component)]
struct ConnectResolveRemoteHead;

#[derive(Component)]
struct ConnectVerifyRemoteRef(Vec<String>);

#[derive(Component)]
struct ConnectListRemoteRefs;

#[derive(Component)]
struct ConnectValidateLog;

#[derive(Component)]
struct ConnectReadRemoteManifest;

#[derive(Component)]
struct ConnectLoadRemoteKey;

#[derive(Component)]
struct ConnectCheckRecipients;

#[derive(Component)]
struct ConnectCheckoutBranch;

#[derive(Component)]
struct ConnectSetUpstream;

#[derive(Component)]
struct ConnectDecodeRemote;

#[derive(Component)]
struct ConnectCollectBefore;

#[derive(Component)]
struct ConnectCollectAfter;

#[derive(Component)]
struct ConnectInitCheck;

#[derive(Component)]
struct ConnectInitAcquireKey;

#[derive(Component)]
struct ConnectInitCreateKey;

#[derive(Component)]
struct ConnectInitLoadPrevious;

#[derive(Component)]
struct ConnectWriteSnapshot;

#[derive(Component)]
struct ConnectGitAdd;

#[derive(Component)]
struct ConnectGitStatus;

#[derive(Component)]
struct ConnectGitCommit;

#[derive(Component)]
struct ConnectCheckCreateOrigin;

#[derive(Component)]
struct ConnectGhRepoCreate;

#[derive(Component)]
struct ConnectReadCurrentBranch;

#[derive(Component)]
struct ConnectPush;

#[derive(Component)]
struct ConnectWriteLocalState;

#[derive(Component)]
struct ConnectRestoreOriginCheck;

#[derive(Component)]
struct ConnectRestoreOriginApply;

#[derive(Component)]
struct FolderDialogTask(Entity);

#[derive(Component)]
struct FsUnitTask(Task<Result<(), String>>);

#[derive(Component)]
struct InitCheckTask(Task<Result<Option<RemoteManifest>, String>>);

#[derive(Component)]
struct RecoveryCheckTask(Task<bool>);

#[derive(Component)]
struct SnapshotLoadTask(Task<Result<BTreeMap<String, LocalEntry>, String>>);

#[derive(Component)]
struct CollectFilesTask(Task<Result<BTreeMap<String, LocalEntry>, String>>);

#[derive(Component)]
struct SnapshotWriteTask(Task<Result<(), String>>);

#[derive(Component)]
struct LocalStateWriteTask(Task<Result<(), String>>);

#[derive(SystemParam)]
struct ConnectValidity<'w, 's> {
    namespaces: Query<'w, 's, &'static Generation<VaultNamespace>, With<KeyNamespace>>,
    keys: Query<'w, 's, &'static Generation<VaultKey>, With<VaultKey>>,
}

impl ConnectValidity<'_, '_> {
    fn valid(
        &self,
        target: &OperationTarget,
        accepted: &OperationTargetRevision,
        canceled: Option<&KeyCanceled>,
        loan: Option<&ConnectKeyLoan>,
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

#[derive(SystemParam)]
struct FailureRouter<'w, 's> {
    commands: Commands<'w, 's>,
    job_wake: Option<Res<'w, vmux_ecs::JobWake>>,
}

impl FailureRouter<'_, '_> {
    fn fail(&mut self, entity: Entity, has_origin: bool, error: String) {
        if has_origin {
            self.commands
                .entity(entity)
                .insert((ConnectPendingFailure(error), ConnectRestoreOriginCheck));
        } else {
            self.commands
                .entity(entity)
                .remove::<(ConnectActive, RepoClaim, ConnectKeyLoan)>()
                .insert(VaultOperationOutcome(Err(error)));
        }
        if let Some(wake) = self.job_wake.as_deref() {
            wake.0.wake_by_ref();
        }
    }
}

pub(super) struct RemoteRepositorySpec<'a>(pub(super) &'a str);

impl RemoteRepositorySpec<'_> {
    pub(super) fn is_valid(&self) -> bool {
        let repository = self.0;
        if repository.is_empty() || repository.starts_with('-') {
            return false;
        }
        if repository.chars().any(char::is_control) {
            return false;
        }
        if repository
            .split_once("::")
            .is_some_and(|(helper, _)| !helper.contains('/'))
        {
            return false;
        }
        let lower = repository.to_ascii_lowercase();
        if repository.contains("://") && !lower.starts_with("https://") {
            return false;
        }
        true
    }

    pub(super) fn is_direct_url(&self) -> bool {
        let lower = self.0.to_ascii_lowercase();
        lower.starts_with("https://")
            || self.0.starts_with("git@")
            || Path::new(self.0).is_absolute()
    }
}

#[cfg(test)]
mod remote_spec_tests {
    use super::RemoteRepositorySpec;

    #[test]
    fn remote_spec_blocks_git_helpers_flags_and_non_https_schemes() {
        assert!(!RemoteRepositorySpec("ext::sh -c id").is_valid());
        assert!(!RemoteRepositorySpec("fd::0").is_valid());
        assert!(!RemoteRepositorySpec("hg::https://example.com/repo").is_valid());
        assert!(!RemoteRepositorySpec("file:///etc/passwd").is_valid());
        assert!(!RemoteRepositorySpec("-u/bin/sh").is_valid());
        assert!(!RemoteRepositorySpec("https://example.com/a\nb").is_valid());

        assert!(RemoteRepositorySpec("https://github.com/org/repo.git").is_valid());
        assert!(RemoteRepositorySpec("https://[::1]/org/repo.git").is_valid());
        assert!(RemoteRepositorySpec("git@github.com:org/repo.git").is_valid());
        assert!(RemoteRepositorySpec("org/repo").is_valid());
        assert!(!RemoteRepositorySpec("org/repo").is_direct_url());
        assert!(RemoteRepositorySpec("https://github.com/org/repo.git").is_direct_url());
    }
}
