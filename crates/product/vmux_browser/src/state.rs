use bevy::prelude::*;
use vmux_layout::state_source::LayoutStateSourcePlugin;

#[cfg(test)]
pub(crate) use vmux_layout::state_source::PagePresentation;

pub(crate) struct StatePlugin;

impl Plugin for StatePlugin {
    fn build(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<LayoutStateSourcePlugin>(),
            "StatePlugin requires LayoutStateSourcePlugin"
        );
    }
}

#[cfg(test)]
mod tests;
