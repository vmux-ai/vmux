use bevy_app::{App, Plugin};

pub use confirm::{
    ConfirmPromptOpened, ConfirmPromptPlugin, ConfirmPromptResolved, ConfirmPromptSet,
    ConfirmPromptState, ConfirmRequest, OpenConfirmPrompt, ResolveConfirmPrompt,
};
pub use toast::{
    DismissAllToasts, DismissToast, PushToast, ToastActionTriggered, ToastConfig, ToastEntry,
    ToastPlugin, ToastQueue, ToastSet, ToastSeverity, TriggerToastAction,
};
pub use undo_bridge::{UndoToastBridgePlugin, UndoToastBridgeSet};

mod confirm;
mod toast;
mod undo_bridge;

pub struct FeedbackPlugin;

impl Plugin for FeedbackPlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        app.add_plugins((ToastPlugin, ConfirmPromptPlugin));
    }
}
