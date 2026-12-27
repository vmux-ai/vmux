use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

pub use model::{
    AlertDialogCompleted, AlertDialogOutcome, AlertDialogRequest, AlertKind, CancelDialogRequest,
    DialogBackend, DialogError, DialogId, DialogKind, DialogOperation, DialogPhase,
    DialogTestBackend, FileDialogCompleted, FileDialogOutcome, FileFilter, OpenFileDialogRequest,
    SaveFileDialogRequest,
};

mod admit;
mod execute;
mod model;
mod platform;

pub struct DialogPlugin;

#[derive(Resource, Default)]
struct Installed;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DialogSet {
    Admit,
    Cancel,
    Execute,
    Retire,
}

impl Plugin for DialogPlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<Installed>() {
            return;
        }
        app.init_resource::<Installed>()
            .init_resource::<DialogBackend>()
            .init_resource::<DialogTestBackend>()
            .add_message::<OpenFileDialogRequest>()
            .add_message::<SaveFileDialogRequest>()
            .add_message::<AlertDialogRequest>()
            .add_message::<CancelDialogRequest>()
            .add_message::<FileDialogCompleted>()
            .add_message::<AlertDialogCompleted>()
            .configure_sets(
                Update,
                (DialogSet::Admit, DialogSet::Cancel, DialogSet::Execute).chain(),
            )
            .add_plugins((admit::AdmitPlugin, execute::ExecutePlugin));
    }

    fn is_unique(&self) -> bool {
        false
    }
}
