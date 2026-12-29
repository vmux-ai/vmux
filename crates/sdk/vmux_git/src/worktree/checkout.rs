use std::fs::File;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use super::CheckoutInfo;
use super::TabWorktreeActivation;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use sha2::{Digest, Sha256};
use vmux_ecs::OperationBundle;
use vmux_ecs::time::{Clock, Deadline};

pub use intake::{
    CancelCheckout, CheckoutFailed, CheckoutPrepared, CommitCheckout, CreateBranchCheckout,
    CreateCheckout, HoldCheckout, ReleaseCheckout, RestoreCheckout, RetainCheckout,
    SelectBranchCheckout,
};
pub use io::{
    BlockingResultData, BlockingResultFilter, Canonicalize, CanonicalizeOutcome, Identify,
    IdentifyOutcome, Inspect, InspectOutcome, RunCommand, RunCommandOutcome,
};
pub use recovery::{CheckoutRecoveryComplete, RecoverCheckouts};

mod activation;
mod base_ref;
mod cleanup;
mod completion;
mod custody;
mod destination;
mod intake;
mod io;
mod lease;
mod materialize;
mod ownership;
mod prepare;
mod recovery;
mod target_path;
#[cfg(test)]
mod tests;

pub struct CheckoutPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct IntakeSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct PrepareSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct BaseRefSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct DestinationSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct TargetPathSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct OwnershipSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct MaterializeSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ActivationSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CommitSet;

impl Plugin for CheckoutPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                IntakeSet,
                PrepareSet,
                BaseRefSet,
                DestinationSet,
                TargetPathSet,
                OwnershipSet,
                MaterializeSet,
                ActivationSet,
                CommitSet,
            )
                .chain()
                .after(recovery::RecoverySet)
                .before(cleanup::CleanupSet),
        )
        .add_plugins((
            io::IoPlugin,
            cleanup::CleanupPlugin,
            custody::CustodyPlugin,
            recovery::RecoveryPlugin,
            intake::IntakePlugin,
            prepare::PreparePlugin,
            base_ref::BaseRefPlugin,
            destination::DestinationPlugin,
            target_path::TargetPathPlugin,
            ownership::OwnershipPlugin,
            materialize::MaterializePlugin,
            activation::ActivationPlugin,
            completion::CompletionPlugin,
        ));
    }
}

#[derive(Component)]
struct KeepCheckout;

#[derive(Component)]
struct CleanupHold(Entity);

#[derive(Component)]
struct Generated;
#[derive(Component)]
struct BranchCreated;
#[derive(Component)]
struct BranchSelected;
#[derive(Component)]
struct Restored;
#[derive(Component)]
struct AbortRequested;
#[derive(Component)]
struct Failure(String);

#[derive(Component)]
struct RequestedBranch(String);
#[derive(Component)]
struct BaseRef(String);

impl BaseRef {
    fn native(reference: &str) -> Self {
        let reference = reference
            .strip_prefix("refs/remotes/")
            .or_else(|| reference.strip_prefix("refs/heads/"))
            .unwrap_or(reference);
        Self(reference.to_string())
    }
}

#[derive(Component)]
struct SourceBranch(String);
#[derive(Component)]
struct DefaultBase(String);
#[derive(Component)]
struct ConfiguredBase(String);
#[derive(Component)]
struct BaseAttempt(usize);
#[derive(Component)]
struct PrunedRegistration;
#[derive(Component)]
struct RestoreMissing;
#[derive(Component)]
struct RecoveryRegistration(PathBuf);
#[derive(Component)]
struct StorageRoot(PathBuf);

impl From<(&StorageRoot, &CheckoutInfo)> for StorageDirectory {
    fn from((storage, repository): (&StorageRoot, &CheckoutInfo)) -> Self {
        let name = repository
            .common_dir
            .parent()
            .and_then(|path| path.file_name())
            .or_else(|| repository.root.file_name())
            .and_then(|name| name.to_str())
            .unwrap_or("repository");
        let digest = Sha256::digest(repository.common_dir.as_os_str().as_encoded_bytes());
        let hash = format!("{digest:x}");
        Self(storage.0.join(format!(
            "{}-{}",
            super::WorktreeName::sanitized(name).0,
            hash.get(..12).unwrap_or(&hash)
        )))
    }
}

#[derive(Component)]
struct Destination(PathBuf);
#[derive(Component)]
struct RelativeDirectory(PathBuf);
#[derive(Component)]
struct RepositoryIdentity(CheckoutInfo);
#[derive(Component)]
struct SourceRepository(Entity);
#[derive(Component)]
struct RepositoryGuard(Arc<File>);
#[derive(Component)]
struct Job(Entity);
struct CheckoutRetry;
type RetryDeadline = Deadline<CheckoutRetry>;

#[derive(Component)]
struct RetryReady;

#[derive(Component)]
struct LeaseCheckout(Entity);
#[derive(Component)]
struct Committed;

#[derive(Component, Clone, Copy)]
pub struct CheckoutTargetRevision(pub u64);
#[derive(Component)]
struct BranchValidated;
#[derive(Component)]
struct Registration;
#[derive(Component)]
struct Prunable;
#[derive(Component)]
struct LocalBranch;
#[derive(Component)]
struct StorageDirectory(PathBuf);
#[derive(Component)]
struct PathAttempt(u64);
#[derive(Component)]
struct Existing;
#[derive(Component)]
struct SourceDirectory(PathBuf);
#[derive(Component)]
struct JournalPath(PathBuf);
#[derive(Component)]
struct MutationMade;
#[derive(Component)]
struct MutationAttempted;
#[derive(Component)]
struct IdentityObserved;
#[derive(Component)]
struct CleanupFinished;
#[derive(Component)]
struct RetainedReason(String);
#[derive(Component)]
struct CreationRevision(String);
#[derive(Component)]
struct JournalWritten;
#[derive(Component)]
struct AddedCheckout(CheckoutInfo);
#[derive(Component)]
struct ActivationMetadata(super::TabWorktree);

#[derive(Component)]
pub struct PreparedCheckout {
    pub activation: TabWorktreeActivation,
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
struct Progress(Phase);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Input,
    Identity,
    Repository,
    Lock,
    LockPause,
    Head,
    Registrations,
    ValidateBranch,
    InitialCommit,
    ReadHead,
    ReadDetached,
    DefaultBase,
    BaseCandidates,
    BaseConfiguration,
    VerifyBase,
    Branches,
    Destination,
    Storage,
    CanonicalStorage,
    ChoosePath,
    InspectDestination,
    CanonicalDestination,
    NormalizeRecovery,
    PruneRegistration,
    Claim,
    Adopt,
    ResolveBase,
    ObserveIdentity,
    Evidence,
    JournalDirectory,
    Journal,
    Add,
    RecordBase,
    Inspect,
    VerifyLink,
    VerifyCheckoutBranch,
    Execution,
    Prepared,
    Waiting,
    CleanupLock,
    CleanupLockPause,
    CleanupRegistration,
    CleanupIdentity,
    CleanupHead,
    CleanupRevision,
    CleanupStatus,
    CleanupCustodyPlan,
    CleanupCustodyJournal,
    CleanupCustodyMove,
    CleanupCustodyInspect,
    CleanupCustodyRecord,
    CleanupCustodyReturnCheck,
    CleanupCustodyReturnPlan,
    CleanupCustodyReturn,
    CleanupReferences,
    CleanupReferenceReview,
    CleanupReferencePause,
    CleanupRemove,
    CleanupBranch,
    CleanupJournal,
    Retained,
    Complete,
}

impl Phase {
    fn cleanup(self) -> bool {
        matches!(
            self,
            Self::CleanupLock
                | Self::CleanupLockPause
                | Self::CleanupRegistration
                | Self::CleanupIdentity
                | Self::CleanupHead
                | Self::CleanupRevision
                | Self::CleanupStatus
                | Self::CleanupCustodyPlan
                | Self::CleanupCustodyJournal
                | Self::CleanupCustodyMove
                | Self::CleanupCustodyInspect
                | Self::CleanupCustodyRecord
                | Self::CleanupCustodyReturnCheck
                | Self::CleanupCustodyReturnPlan
                | Self::CleanupCustodyReturn
                | Self::CleanupReferences
                | Self::CleanupReferenceReview
                | Self::CleanupReferencePause
                | Self::CleanupRemove
                | Self::CleanupBranch
                | Self::CleanupJournal
                | Self::Retained
        )
    }
}

struct PauseRetry(Entity);

impl Command for PauseRetry {
    type Out = ();

    fn apply(self, world: &mut World) {
        let deadline = RetryDeadline::after(world.resource::<Clock>(), Duration::from_millis(20));
        if let Ok(mut entity) = world.get_entity_mut(self.0) {
            entity.remove::<RetryReady>().insert(deadline);
        }
    }
}

struct StartIo<C>(Entity, C);

impl<C: Component> Command for StartIo<C> {
    type Out = ();

    fn apply(self, world: &mut World) {
        if world.get_entity(self.0).is_err() {
            return;
        }
        let task = world
            .spawn((
                Name::new("Managed checkout IO"),
                vmux_ecs::Active,
                OperationBundle::try_new("managed-checkout-io").expect("fixed checkout IO kind"),
                self.1,
                ChildOf(self.0),
            ))
            .id();
        if let Ok(mut entity) = world.get_entity_mut(self.0) {
            entity.insert(Job(task));
        }
    }
}

struct FinishStep(Entity, Entity, Phase);

impl Command for FinishStep {
    type Out = ();

    fn apply(self, world: &mut World) {
        if let Ok(entity) = world.get_entity_mut(self.1) {
            entity.despawn();
        }
        if let Ok(mut entity) = world.get_entity_mut(self.0) {
            entity.remove::<Job>().insert(Progress(self.2));
        }
    }
}

struct FailStep(Entity, Entity, String);

impl Command for FailStep {
    type Out = ();

    fn apply(self, world: &mut World) {
        let error = match world.get::<Failure>(self.0) {
            Some(previous) => format!("{}; {}", previous.0, self.2),
            None => self.2,
        };
        if let Ok(entity) = world.get_entity_mut(self.1) {
            entity.despawn();
        }
        if let Ok(mut entity) = world.get_entity_mut(self.0) {
            entity
                .remove::<Job>()
                .insert((Failure(error), Progress(Phase::Complete)));
        }
    }
}

struct RetainStep(Entity, Option<Entity>, String);

impl Command for RetainStep {
    type Out = ();

    fn apply(self, world: &mut World) {
        if let Some(job) = self.1
            && let Ok(entity) = world.get_entity_mut(job)
        {
            entity.despawn();
        }
        if let Ok(mut entity) = world.get_entity_mut(self.0) {
            entity
                .remove::<Job>()
                .insert((RetainedReason(self.2), Progress(Phase::Retained)));
        }
    }
}
