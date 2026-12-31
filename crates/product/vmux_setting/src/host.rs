pub use appearance::{ColorSchemeChanged, ResolvedColorScheme, ResolvedScheme, SystemAppearance};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
pub use capture::{
    CaptureToolPlugin, RecordStartRequest, RecordStartResponse, RecordStopRequest,
    RecordStopResponse, RecordingInfo, ScreenshotImage, ScreenshotRequest, ScreenshotResponse,
};
pub use flag_tool::FlagToolPlugin;
pub use flags::SettingsFlagsPlugin;
pub use state::Settings;
pub use tool::SettingToolPlugin;
use vmux_contract::page::SettingsPageSpawnRequest;
use vmux_ecs::{DomainSet, PageOpenRequest, PageOpenTarget, PipelinePlugin};

pub(crate) use crate::runtime::{
    SettingsDocument, SettingsPatch, SettingsRuntimePlugin, SettingsSaveRequest, SettingsSyncSet,
};

mod agent;
mod appearance;
mod capture;
mod flag_tool;
mod flags;
mod projection;
mod state;
mod tool;

#[vmux_page::page]
pub struct SettingPlugin;

impl Plugin for SettingPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::SettingsPage::plugin());
        #[cfg(feature = "feature-flags")]
        if app.is_plugin_added::<vmux_flag::RuntimePlugin>() {
            app.add_plugins(crate::feature_flags::FeaturePagePlugin);
        }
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
        .add_message::<SettingsPageSpawnRequest>()
        .add_systems(Update, respond_settings_spawn.in_set(DomainSet::Domain));
    }
}

fn respond_settings_spawn(
    mut reader: PopulatedMessageReader<SettingsPageSpawnRequest>,
    mut page_open: MessageWriter<PageOpenRequest>,
) {
    for req in reader.read() {
        page_open.write(PageOpenRequest {
            target: PageOpenTarget::Stack(req.target_stack),
            url: SettingPlugin::url().to_string(),
            request_id: None,
        });
    }
}
