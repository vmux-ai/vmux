use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::PipelinePlugin;
use vmux_ecs::input::NativeKey;
use vmux_manifest::settings::SettingsSectionPlugin;

use crate::overrides::OverridesPlugin;
use crate::settings::Settings;

pub use sync::{GLOBAL_HOTKEY_SCOPE, GlobalHotkeyBinding, GlobalHotkeyBindings};
pub use vmux_ecs::{BypassKeymap, CommandCaller};

mod dispatch;
mod sync;
#[cfg(test)]
mod tests;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShortcutSyncSet;

pub(crate) struct ShortcutInputPlugin {
    pub(crate) persist_overrides: bool,
}

impl Plugin for ShortcutInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            PipelinePlugin,
            SettingsSectionPlugin::<Settings>::default(),
            OverridesPlugin {
                persist: self.persist_overrides,
            },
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
