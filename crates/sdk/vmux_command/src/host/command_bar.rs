use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_layout::{
    Overlay, OverlayBehavior, OverlayId, OverlayInset, OverlayOpen, OverlayPlacement,
    OverlayPlugin, OverlaySize, ViewportAnchor,
};
use vmux_manifest::command::{CommandBar, CommandBarDismiss};

pub use controller::WriteCommandBarRequests;

mod completion;
mod controller;
mod palette;
mod panel;
mod work_snapshot;

pub(super) struct CommandBarPlugin;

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

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<OverlayPlugin>(),
            "CommandBarPlugin requires vmux_layout::OverlayPlugin"
        );
    }
}

fn spawn(mut commands: Commands) {
    commands.spawn((
        Name::new("Command bar"),
        CommandBar,
        Overlay,
        OverlayId("command-bar".to_string()),
        OverlayOpen(false),
        OverlaySize::default(),
        OverlayPlacement::Viewport {
            anchor: ViewportAnchor::Top,
            inset: OverlayInset { x: 0.0, y: 0.0 },
        },
        OverlayBehavior {
            blocking: true,
            dismiss_on_outside: true,
            dismiss_on_escape: true,
            restore_focus: true,
        },
    ));
}
