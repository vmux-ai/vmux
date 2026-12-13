pub(crate) use crate::core::{
    AppSettings, SettingsPolicyPlugin, SettingsRuntimePlugin, SettingsSaveRequest, runtime,
};
pub use appearance::{ColorSchemeChanged, ResolvedColorScheme, ResolvedScheme, SystemAppearance};
use bevy_app::prelude::*;
use bevy_ecs::message::MessageReader;
use bevy_ecs::prelude::*;
pub use state::Settings;
pub use tool::SettingToolPlugin;
use vmux_command::ReadCommandRequests;
use vmux_ecs::{PageOpenRequest, PageOpenTarget};

mod agent;
mod appearance;
mod projection;
mod state;
mod tool;

#[vmux_page::page]
pub struct SettingsPlugin;

impl Plugin for SettingsPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(ui)]
        app.add_plugins(crate::ui::SettingsPage::plugin());
        app.add_plugins((
            agent::AgentSettingsPlugin,
            SettingsRuntimePlugin,
            SettingsPolicyPlugin,
            SettingToolPlugin,
            state::StatePlugin,
            projection::ProjectionPlugin,
            appearance::AppearancePlugin,
            vmux_layout::LayoutContractPlugin,
        ))
        .add_message::<vmux_ecs::page::SettingsPageSpawnRequest>()
        .add_systems(Update, respond_settings_spawn.in_set(ReadCommandRequests));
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
