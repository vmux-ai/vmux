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
#[allow(dead_code)]
mod linux_codec;
mod model;
mod platform;
#[allow(dead_code)]
mod win32_codec;

pub struct DialogPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DialogSet {
    Admit,
    Cancel,
    Execute,
    Retire,
}

impl Plugin for DialogPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DialogBackend>()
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
}
