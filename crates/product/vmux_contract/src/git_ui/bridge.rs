use bevy_app::{App, Plugin};

mod diff;
mod directory;
mod operations;
mod prompts;
mod selection;
mod working_tree;

pub struct GitUiBridgePlugin;

impl Plugin for GitUiBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            selection::SelectionBridgePlugin,
            prompts::PromptsBridgePlugin,
            diff::DiffBridgePlugin,
            directory::DirectoryBridgePlugin,
            working_tree::WorkingTreeBridgePlugin,
            operations::OperationsBridgePlugin,
        ));
    }
}
