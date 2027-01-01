use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use dioxus::prelude::*;
use vmux_account::settings_flags::{SettingsFlagsHost, SettingsFlagsUiState};
use vmux_api::BuiltinIcon;
use vmux_api::address::PageAddressUiState;
use vmux_api::json::JsonValue;
use vmux_api::page_location::PageLocationUiState;
use vmux_contract::page_open::{OpenPolicy, OpenRequest};
use vmux_contract::setting::{
    CheckForUpdatesEvent, SettingsEditRequest, SettingsFilterRequest, SettingsPageBridgePlugin,
    SettingsRequest, SettingsResetRequest,
};
use vmux_ecs::page::HostedUiPlugin;
use vmux_manifest::command::MappedCommandPlugin;
use vmux_setting::Settings;
use vmux_setting::state::SettingsUiState;
use vmux_setting::ui::{ExtraSection, SettingsView};
use vmux_ui::hooks::{send, use_ui_state};
use vmux_ui::i18n::translate;
use vmux_ui::theme::ThemeUiState;

use crate::flags_section::FlagsSection;
use crate::plugin::Feature as AppFeature;

#[vmux_page::page(
    owner = AppFeature,
    page = "settings",
    component = SettingsPageView,
    states = [
        PageAddressUiState,
        PageLocationUiState,
        ThemeUiState,
        SettingsUiState,
        SettingsFlagsUiState
    ]
)]
pub(crate) struct SettingsPage;

pub(crate) struct SettingPagePlugin;

impl Plugin for SettingPagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            HostedUiPlugin::<Settings>::new(SettingsPage::manifest()),
            HostedUiPlugin::<SettingsFlagsHost>::new(SettingsPage::manifest()),
            SettingsPageBridgePlugin,
            SettingsPage::plugin(),
            MappedCommandPlugin::<OpenRequest, AppFeature> {
                ids: &["open_settings"],
                map: |_| {
                    Some(OpenRequest {
                        url: Some(SettingsPage::url().to_string()),
                        policy: OpenPolicy::FocusReusable,
                    })
                },
                owner: PhantomData,
            },
        ));
    }
}

#[component]
fn SettingsPageView() -> Element {
    let settings = (use_ui_state::<SettingsUiState>().state)();
    let flags_state = (use_ui_state::<SettingsFlagsUiState>().state)();
    let location = (use_ui_state::<PageLocationUiState>().state)();
    let top_query = settings.query.trim().to_ascii_lowercase();
    let flags_title = translate("settings-flags-title");
    let flags_matches_top_query = top_query.is_empty()
        || flags_title.to_ascii_lowercase().contains(&top_query)
        || flags_state.rows.iter().any(|row| {
            row.key.to_ascii_lowercase().contains(&top_query)
                || row.description.to_ascii_lowercase().contains(&top_query)
                || row.owner.to_ascii_lowercase().contains(&top_query)
        });
    let show_flags =
        (flags_state.total_count > 0 || !flags_state.rows.is_empty()) && flags_matches_top_query;
    let labs_index = settings.sections.len();
    let extra_sections = if show_flags {
        vec![ExtraSection {
            id: "labs".to_string(),
            title: flags_title,
            icon: BuiltinIcon::Puzzle,
            body: rsx! {
                FlagsSection {
                    index: labs_index,
                    state: flags_state,
                }
            },
        }]
    } else {
        Vec::new()
    };

    rsx! {
        SettingsView {
            state: settings,
            fragment: location.fragment,
            extra_sections,
            on_filter: move |query: String| {
                let _ = send(&SettingsFilterRequest { query });
            },
            on_set: move |(path, value): (String, JsonValue)| {
                let _ = send(&SettingsRequest { path, value });
            },
            on_edit: move |(path, draft): (String, String)| {
                let _ = send(&SettingsEditRequest { path, draft });
            },
            on_reset: move |path: String| {
                let _ = send(&SettingsResetRequest { path });
            },
            on_check_updates: Some(EventHandler::new(move |()| {
                let _ = send(&CheckForUpdatesEvent);
            })),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::Messages;
    use vmux_ecs::PageMetadata;
    use vmux_ecs::page::HostsPage;
    use vmux_ecs::time::TimePlugin;
    use vmux_manifest::command::{CommandInvocation, CommandRuntimePlugin};
    use vmux_manifest::manifest::ManifestPlugin;

    #[test]
    fn open_settings_command_requests_reusable_settings_page() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), TimePlugin),
            vmux_manifest::RegistryPlugin,
            ManifestPlugin::new(AppFeature::MANIFEST),
            CommandRuntimePlugin,
            SettingPagePlugin,
        ));

        let caller = app.world_mut().spawn_empty().id();
        for _ in 0..3 {
            app.world_mut()
                .write_message(CommandInvocation::from((caller, "open_settings")));
        }
        app.update();

        let opens: Vec<OpenRequest> = app
            .world_mut()
            .resource_mut::<Messages<OpenRequest>>()
            .drain()
            .collect();
        assert_eq!(opens.len(), 3);
        for request in opens {
            assert_eq!(request.url.as_deref(), Some(SettingsPage::url()));
            assert_eq!(request.policy, OpenPolicy::FocusReusable);
        }
    }

    #[test]
    fn hosted_ui_marks_and_unmarks_settings_pages_by_url() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), TimePlugin),
            HostedUiPlugin::<Settings>::new(SettingsPage::manifest()),
        ));
        let matching = app
            .world_mut()
            .spawn((
                HostsPage,
                PageMetadata {
                    url: SettingsPage::url().to_string(),
                    ..Default::default()
                },
            ))
            .id();
        let decoy = app
            .world_mut()
            .spawn((
                HostsPage,
                PageMetadata {
                    url: "vmux://history/".to_string(),
                    ..Default::default()
                },
            ))
            .id();
        app.update();
        assert!(app.world().get::<Settings>(matching).is_some());
        assert!(app.world().get::<Settings>(decoy).is_none());

        app.world_mut().entity_mut(matching).insert(PageMetadata {
            url: "vmux://history/".to_string(),
            ..Default::default()
        });
        app.update();
        assert!(app.world().get::<Settings>(matching).is_none());
    }
}
