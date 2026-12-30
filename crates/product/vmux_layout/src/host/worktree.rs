use bevy_app::prelude::*;

pub(crate) use observation::CheckoutObservation;
pub use vmux_git::worktree::{
    CancelCheckout, CheckoutFailed, CheckoutPlugin, CheckoutPrepared, CheckoutRecoveryComplete,
    CheckoutRecoveryPlugin, CheckoutTargetRevision, CheckoutWorkDirectory, CommitCheckout,
    CreateBranchCheckout, CreateCheckout, GeneratedTabName, HoldCheckout, JobsPlugin,
    ManagedWorktreeRoot, PageOpenWaitForWorktree, PreparedCheckout, RecoverCheckouts,
    ReleaseCheckout, RestoreCheckout, RetainCheckout, SelectBranchCheckout,
    TabDirectoryObservationKind, TabDirectoryObserved, TabDirectoryRebindSet,
    TabWorktreeActivation, TabWorktreeCurrent, TabWorktreePending, TabWorktreeReady,
    WorktreeFingerprintError, WorktreeName,
};

mod observation;
mod reconcile;
#[cfg(test)]
mod tests;

pub struct WorktreePlugin;

impl Plugin for WorktreePlugin {
    fn build(&self, app: &mut App) {
        app.register_required_components::<crate::tab::Tab, CheckoutObservation>()
            .add_plugins((
                CheckoutRecoveryPlugin,
                reconcile::ReconcilePlugin,
                observation::ObservationPlugin,
            ));
    }
}
