use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_transform::prelude::Transform;
use vmux_ecs::overlay::WindowOverlay;
use vmux_flex::prelude::*;

use crate::host::bundle::CommandBar;

pub use controller::{
    CommandBarNativeSize, CommandBarOpenRequest, PendingCommandBarReveal, WriteCommandBarRequests,
};
pub use panel::CommandBarPanelActive;

mod completion;
mod controller;
mod palette;
mod panel;
mod work_snapshot;

#[derive(EntityEvent)]
pub struct CommandBarDismiss {
    #[event_target]
    webview: Entity,
    restore_keyboard: bool,
}

impl CommandBarDismiss {
    pub fn new(webview: Entity, restore_keyboard: bool) -> Self {
        Self {
            webview,
            restore_keyboard,
        }
    }
}

pub struct CommandBarPlugin;

impl Plugin for CommandBarPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            completion::CompletionPlugin,
            controller::ControllerPlugin,
            palette::PalettePlugin,
            panel::PanelPlugin,
        ))
        .add_systems(Startup, spawn);
    }
}

fn spawn(mut commands: Commands) {
    commands.spawn((
        CommandBar,
        WindowOverlay,
        Node {
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(0.0),
            display: Display::None,
            ..Default::default()
        },
        Transform::default(),
        Visibility::Hidden,
    ));
}
