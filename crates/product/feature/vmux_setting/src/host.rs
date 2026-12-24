pub use appearance::{ColorSchemeChanged, ResolvedColorScheme, ResolvedScheme, SystemAppearance};
use bevy_app::prelude::*;
use bevy_ecs::message::MessageReader;
use bevy_ecs::prelude::*;
pub use flag_tool::FlagToolPlugin;
pub use flags::SettingsFlagsPlugin;
pub use state::Settings;
pub use tool::SettingToolPlugin;
use vmux_ecs::{DomainSet, PageOpenRequest, PageOpenTarget, PipelinePlugin};

pub(crate) use crate::runtime::{
    SettingsDocument, SettingsPatch, SettingsRuntimePlugin, SettingsSaveRequest, SettingsSyncSet,
};

mod agent;
mod appearance;
mod flag_tool;
mod flags;
mod projection;
mod state;
mod tool;

#[vmux_page::page]
pub struct SettingsPlugin;

impl Plugin for SettingsPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::SettingsPage::plugin());
        app.add_plugins((
            PipelinePlugin,
            agent::AgentSettingsPlugin,
            SettingsRuntimePlugin,
            SettingToolPlugin,
            SettingsFlagsPlugin,
            state::StatePlugin,
            projection::ProjectionPlugin,
            appearance::AppearancePlugin,
        ))
        .add_message::<vmux_ecs::page::SettingsPageSpawnRequest>()
        .add_systems(
            Update,
            respond_settings_spawn
                .in_set(DomainSet::Domain)
                .run_if(on_message::<vmux_ecs::page::SettingsPageSpawnRequest>),
        );
    }
}

fn respond_settings_spawn(
    mut reader: MessageReader<vmux_ecs::page::SettingsPageSpawnRequest>,
    mut page_open: MessageWriter<PageOpenRequest>,
) {
    for req in reader.read() {
        page_open.write(PageOpenRequest {
            target: PageOpenTarget::Stack(req.target_stack),
            url: SettingsPlugin::url().to_string(),
            request_id: None,
        });
    }
}
