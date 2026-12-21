use bevy::prelude::*;
use vmux_layout::state_source::LayoutStateSourcePlugin;

#[cfg(test)]
pub(crate) use vmux_layout::state_source::PagePresentation;

pub(crate) struct StatePlugin;

impl Plugin for StatePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<LayoutStateSourcePlugin>() {
            app.add_plugins(LayoutStateSourcePlugin);
        }
    }
}

#[cfg(test)]
mod tests;
