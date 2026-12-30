use bevy_ecs::prelude::*;

use super::super::model::ExtensionWindowSnapshot;

#[derive(Component, Clone, Debug)]
pub(crate) struct VirtualWindowSnapshot {
    pub(crate) focused: bool,
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) window_type: String,
    pub(crate) state: String,
}

impl From<&ExtensionWindowSnapshot> for VirtualWindowSnapshot {
    fn from(window: &ExtensionWindowSnapshot) -> Self {
        Self {
            focused: window.focused,
            left: window.left,
            top: window.top,
            width: window.width,
            height: window.height,
            window_type: window.window_type.clone(),
            state: window.state.clone(),
        }
    }
}

impl From<(&VirtualWindowSnapshot, i32)> for ExtensionWindowSnapshot {
    fn from((snapshot, id): (&VirtualWindowSnapshot, i32)) -> Self {
        Self {
            id,
            focused: snapshot.focused,
            left: snapshot.left,
            top: snapshot.top,
            width: snapshot.width,
            height: snapshot.height,
            incognito: false,
            window_type: snapshot.window_type.clone(),
            state: snapshot.state.clone(),
            always_on_top: false,
        }
    }
}
