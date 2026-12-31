pub use appearance::{ColorSchemeChanged, ResolvedColorScheme, ResolvedScheme, SystemAppearance};
use bevy_app::prelude::*;
pub use state::Settings;
use vmux_ecs::PipelinePlugin;
use vmux_manifest::manifest::ManifestPlugin;

use crate::runtime::SettingsRuntimePlugin;

mod appearance;
mod projection;
mod state;

pub struct SettingPlugin;

impl Plugin for SettingPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ManifestPlugin::new(crate::Feature::MANIFEST),
            PipelinePlugin,
            SettingsRuntimePlugin,
            state::StatePlugin,
            projection::ProjectionPlugin,
            appearance::AppearancePlugin,
        ));
    }
}
