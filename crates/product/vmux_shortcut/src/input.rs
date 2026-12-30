use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::PipelinePlugin;
use vmux_ecs::input::NativeKey;
use vmux_manifest::settings::SettingsSectionPlugin;

use crate::overrides::ShortcutOverridesPlugin;
use crate::settings::ShortcutSettings;

pub use sync::{GLOBAL_HOTKEY_SCOPE, GlobalHotkeyBinding, GlobalHotkeyBindings};

mod dispatch;
mod sync;
#[cfg(test)]
mod tests;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShortcutSyncSet;

pub struct ShortcutInputPlugin;

impl Plugin for ShortcutInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            PipelinePlugin,
            SettingsSectionPlugin::<ShortcutSettings>::default(),
            ShortcutOverridesPlugin,
            sync::ShortcutSyncPlugin,
            dispatch::ShortcutDispatchPlugin,
        ));
    }
}

#[derive(Component, Default)]
pub struct PendingPrefix {
    pub accepted: Option<(NativeKey, Instant)>,
    pub repeating: bool,
    pub(super) window: Option<Entity>,
    pub(super) suppressed: bool,
    pub(super) text_entry: bool,
}
