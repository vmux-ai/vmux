use bevy::prelude::*;
use vmux_ecs::agent::AgentRequestAppExt;
use vmux_layout::bookmark::{
    AddRequest, CreateFolderRequest, PinRequest, PinUrlRequest, RemoveRequest, UnpinRequest,
};

pub use tool::BookmarkToolPlugin;

mod cli;
#[cfg(target_os = "macos")]
mod menu;
mod tool;

pub struct BookmarkPlugin;

impl Plugin for BookmarkPlugin {
    fn build(&self, app: &mut App) {
        app.add_agent_message::<AddRequest>()
            .add_agent_message::<CreateFolderRequest>()
            .add_agent_message::<PinRequest>()
            .add_agent_message::<PinUrlRequest>()
            .add_agent_message::<RemoveRequest>()
            .add_agent_message::<UnpinRequest>()
            .add_plugins((crate::store::BookmarkStorePlugin, BookmarkToolPlugin));

        #[cfg(target_os = "macos")]
        app.add_plugins(menu::BookmarkMenuPlugin);
    }
}
