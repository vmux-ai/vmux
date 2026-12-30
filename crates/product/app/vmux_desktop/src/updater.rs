use std::collections::BTreeMap;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::{UpdateStage, UpdateState};
use vmux_setting::{
    GeneralSettings, UpdateChannel,
    event::{CheckForUpdatesRequest, CurrentUpdateCheckStatus, UpdateCheckStatus},
};
use vmux_window::update::{
    CheckUpdatesRequest, UpdateConfig, UpdatePhase, UpdatePlugin as WindowUpdatePlugin,
    UpdatePolicy, UpdateSet, UpdateStatus,
};

use crate::platform::DesktopEnvConfig;

const STABLE_CHANNEL: &str = "stable";
const PREVIEW_CHANNEL: &str = "preview";

#[derive(Clone, Debug)]
pub(super) struct UpdatePlugin {
    config: UpdateConfig,
}

impl UpdatePlugin {
    fn default_pubkey() -> String {
        let runtime = if cfg!(any(test, debug_assertions))
            || !matches!(vmux_profile::BUILD_PROFILE, "release")
        {
            DesktopEnvConfig::from(()).update_public_key
        } else {
            None
        };
        Self::pubkey_from_env(runtime, option_env!("VMUX_UPDATE_PUBLIC_KEY"))
    }

    fn pubkey_from_env(runtime: Option<String>, build_time: Option<&'static str>) -> String {
        runtime
            .filter(|value| !value.trim().is_empty())
            .or_else(|| build_time.map(ToString::to_string))
            .unwrap_or_default()
    }

    fn channel_name(channel: UpdateChannel) -> &'static str {
        match channel {
            UpdateChannel::Stable => STABLE_CHANNEL,
            UpdateChannel::Preview => PREVIEW_CHANNEL,
        }
    }
}

impl Default for UpdatePlugin {
    fn default() -> Self {
        let config = UpdateConfig {
            current_version: env!("CARGO_PKG_VERSION").to_string(),
            pubkey: Self::default_pubkey(),
            endpoints: BTreeMap::from([
                (
                    STABLE_CHANNEL.to_string(),
                    vmux_profile::Product::STABLE_ENDPOINT.to_string(),
                ),
                (
                    PREVIEW_CHANNEL.to_string(),
                    vmux_profile::Product::PREVIEW_ENDPOINT.to_string(),
                ),
            ]),
            initial_delay: Duration::from_secs(5),
            poll_interval: Duration::from_secs(3600),
        };
        Self { config }
    }
}

impl Plugin for UpdatePlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<DesktopEnvConfig>() {
            app.insert_resource(DesktopEnvConfig::from(()));
        }
        app.add_plugins(WindowUpdatePlugin::new(self.config.clone()))
            .add_systems(Startup, spawn_update_state)
            .add_systems(
                Update,
                (sync_policy, forward_requests).before(UpdateSet::Schedule),
            )
            .add_systems(Update, project_status.after(UpdateSet::Schedule));
    }
}

fn spawn_update_state(existing: Query<(), With<UpdateState>>, mut commands: Commands) {
    if existing.is_empty() {
        commands.spawn((Name::new("Update state"), UpdateState::default()));
    }
}

fn sync_policy(settings: Query<&GeneralSettings>, mut policy: Query<&mut UpdatePolicy>) {
    let (Ok(settings), Ok(mut policy)) = (settings.single(), policy.single_mut()) else {
        return;
    };
    let channel = UpdatePlugin::channel_name(settings.update_channel);
    if policy.active_channel != channel {
        policy.active_channel = channel.to_string();
    }
    if policy.auto_check != settings.auto_update {
        policy.auto_check = settings.auto_update;
    }
}

fn forward_requests(
    mut manual_requests: MessageReader<CheckForUpdatesRequest>,
    mut update_requests: MessageWriter<CheckUpdatesRequest>,
) {
    if manual_requests.read().count() > 0 {
        update_requests.write(CheckUpdatesRequest::default());
    }
}

fn project_status(
    status: Query<Ref<UpdateStatus>>,
    env: Res<DesktopEnvConfig>,
    mut state: Single<&mut UpdateState>,
    mut check_status: Single<&mut CurrentUpdateCheckStatus>,
) {
    let Ok(status) = status.single() else {
        return;
    };
    if !status.is_changed() {
        return;
    }
    match status.phase {
        UpdatePhase::Idle => {
            check_status.0 = UpdateCheckStatus::Idle;
        }
        UpdatePhase::Checking => {
            check_status.0 = UpdateCheckStatus::Checking;
        }
        UpdatePhase::Downloading => {
            let version = status.version.clone().unwrap_or_default();
            check_status.0 = UpdateCheckStatus::Downloading {
                version: version.clone(),
            };
            **state = UpdateState {
                stage: UpdateStage::Downloading,
                version,
                downloaded: status.downloaded,
                total: status.total,
            };
        }
        UpdatePhase::Installing => {
            let version = status.version.clone().unwrap_or_default();
            check_status.0 = UpdateCheckStatus::Installing {
                version: version.clone(),
            };
            **state = UpdateState {
                stage: UpdateStage::Installing,
                version,
                ..Default::default()
            };
        }
        UpdatePhase::ReadyToRestart => {
            let version = status.version.clone().unwrap_or_default();
            check_status.0 = UpdateCheckStatus::Ready {
                version: version.clone(),
            };
            **state = UpdateState {
                stage: UpdateStage::Ready,
                version,
                ..Default::default()
            };
        }
        UpdatePhase::UpToDate => {
            check_status.0 = UpdateCheckStatus::UpToDate;
        }
        UpdatePhase::Failed => {
            check_status.0 = if (!cfg!(test) && cfg!(debug_assertions)) || env.test_env_present {
                UpdateCheckStatus::Unavailable
            } else {
                UpdateCheckStatus::Failed
            };
            if state.stage != UpdateStage::Idle && state.stage != UpdateStage::Ready {
                **state = UpdateState::default();
            }
        }
        UpdatePhase::Unavailable => {
            check_status.0 = UpdateCheckStatus::Unavailable;
        }
    }
}

#[cfg(test)]
mod tests {
    use vmux_ecs::time::TimePlugin;

    use super::*;

    #[test]
    fn default_endpoints_match_release_channels() {
        let updater = UpdatePlugin::default();

        assert_eq!(
            updater
                .config
                .endpoints
                .get(STABLE_CHANNEL)
                .map(String::as_str),
            Some("https://vmux.ai/updates.json")
        );
        assert_eq!(
            updater
                .config
                .endpoints
                .get(PREVIEW_CHANNEL)
                .map(String::as_str),
            Some("https://github.com/vmux-ai/vmux/releases/download/nightly/updates-preview.json")
        );
    }

    #[test]
    fn default_updater_checks_after_launch_and_hourly() {
        let updater = UpdatePlugin::default();

        assert_eq!(updater.config.initial_delay, Duration::from_secs(5));
        assert_eq!(updater.config.poll_interval, Duration::from_secs(3600));
    }

    #[test]
    fn default_pubkey_uses_runtime_env_first() {
        let pubkey = UpdatePlugin::pubkey_from_env(Some("runtime".to_string()), Some("build"));

        assert_eq!(pubkey, "runtime");
    }

    #[test]
    fn default_pubkey_falls_back_to_build_env() {
        let pubkey = UpdatePlugin::pubkey_from_env(None, Some("build"));

        assert_eq!(pubkey, "build");
    }

    #[test]
    fn default_pubkey_is_empty_when_env_is_missing() {
        let pubkey = UpdatePlugin::pubkey_from_env(None, None);

        assert_eq!(pubkey, "");
    }

    #[test]
    fn bridge_syncs_settings_and_projects_status_transitions() {
        let mut app = App::new();
        app.add_message::<CheckForUpdatesRequest>().add_plugins((
            TimePlugin,
            UpdatePlugin {
                config: UpdateConfig {
                    current_version: "1.0.0".into(),
                    endpoints: BTreeMap::from([
                        (
                            STABLE_CHANNEL.to_string(),
                            "https://example.com/stable.json".to_string(),
                        ),
                        (
                            PREVIEW_CHANNEL.to_string(),
                            "https://example.com/preview.json".to_string(),
                        ),
                    ]),
                    ..Default::default()
                },
            },
        ));
        app.world_mut().spawn(GeneralSettings {
            auto_update: false,
            update_channel: UpdateChannel::Preview,
        });
        app.world_mut().spawn(CurrentUpdateCheckStatus::default());

        app.update();

        let policy = app
            .world_mut()
            .query::<&UpdatePolicy>()
            .single(app.world())
            .expect("single UpdatePolicy")
            .clone();
        assert_eq!(policy.active_channel, PREVIEW_CHANNEL);
        assert!(!policy.auto_check);

        *app.world_mut()
            .query::<&mut UpdateStatus>()
            .single_mut(app.world_mut())
            .expect("single UpdateStatus") = UpdateStatus {
            phase: UpdatePhase::Downloading,
            version: Some("2.0.0".into()),
            downloaded: 42,
            total: 100,
            error: None,
        };
        app.update();
        let mut states = app.world_mut().query::<&UpdateState>();
        assert_eq!(
            *states.single(app.world()).unwrap(),
            UpdateState {
                stage: UpdateStage::Downloading,
                version: "2.0.0".into(),
                downloaded: 42,
                total: 100,
            }
        );
        let mut statuses = app.world_mut().query::<&CurrentUpdateCheckStatus>();
        assert_eq!(
            statuses.single(app.world()).unwrap().0,
            UpdateCheckStatus::Downloading {
                version: "2.0.0".into(),
            }
        );

        *app.world_mut()
            .query::<&mut UpdateStatus>()
            .single_mut(app.world_mut())
            .expect("single UpdateStatus") = UpdateStatus {
            phase: UpdatePhase::Failed,
            error: Some("boom".into()),
            ..Default::default()
        };
        app.update();
        let mut states = app.world_mut().query::<&UpdateState>();
        assert_eq!(states.single(app.world()).unwrap().stage, UpdateStage::Idle);
        let mut statuses = app.world_mut().query::<&CurrentUpdateCheckStatus>();
        assert_eq!(
            statuses.single(app.world()).unwrap().0,
            UpdateCheckStatus::Failed
        );

        *app.world_mut()
            .query::<&mut UpdateStatus>()
            .single_mut(app.world_mut())
            .expect("single UpdateStatus") = UpdateStatus {
            phase: UpdatePhase::ReadyToRestart,
            version: Some("2.0.0".into()),
            ..Default::default()
        };
        app.update();
        let mut states = app.world_mut().query::<&UpdateState>();
        assert_eq!(
            *states.single(app.world()).unwrap(),
            UpdateState {
                stage: UpdateStage::Ready,
                version: "2.0.0".into(),
                ..Default::default()
            }
        );
        let mut statuses = app.world_mut().query::<&CurrentUpdateCheckStatus>();
        assert_eq!(
            statuses.single(app.world()).unwrap().0,
            UpdateCheckStatus::Ready {
                version: "2.0.0".into(),
            }
        );
    }
}
