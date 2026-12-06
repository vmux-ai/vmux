use std::time::Duration;

use bevy::prelude::*;
use vmux_git::GitCheckForUpdatesRequest;
use vmux_layout::UpdateState;
use vmux_setting::{
    AppSettings, UpdateChannel,
    event::{CheckForUpdatesRequest, CurrentUpdateCheckStatus, UpdateCheckStatus},
};
use vmux_update::{
    CheckUpdatesRequest, UpdateConfig, UpdatePhase, UpdatePolicy, UpdateSet, UpdateStatus,
};

const STABLE_CHANNEL: &str = "stable";
const PREVIEW_CHANNEL: &str = "preview";

#[derive(Clone, Debug)]
pub(super) struct UpdatePlugin {
    config: UpdateConfig,
}

impl UpdatePlugin {
    fn default_pubkey() -> String {
        Self::pubkey_from_env(
            std::env::var("VMUX_UPDATE_PUBLIC_KEY").ok(),
            option_env!("VMUX_UPDATE_PUBLIC_KEY"),
        )
    }

    fn pubkey_from_env(runtime: Option<String>, build_time: Option<&'static str>) -> String {
        runtime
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
        let mut endpoints = std::collections::BTreeMap::new();
        endpoints.insert(
            STABLE_CHANNEL.to_string(),
            vmux_profile::Product::stable_endpoint().to_string(),
        );
        endpoints.insert(
            PREVIEW_CHANNEL.to_string(),
            vmux_profile::Product::preview_endpoint().to_string(),
        );
        let config = UpdateConfig {
            endpoints,
            pubkey: Self::default_pubkey().to_string(),
            initial_delay: Duration::from_secs(5),
            poll_interval: Duration::from_secs(3600),
            current_version: env!("CARGO_PKG_VERSION").to_string(),
        };
        Self { config }
    }
}

impl Plugin for UpdatePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(vmux_update::UpdatePlugin::new(self.config.clone()))
            .add_systems(
                Update,
                (sync_policy, forward_requests).before(UpdateSet::Schedule),
            )
            .add_systems(Update, project_status.after(UpdateSet::Schedule));
    }
}

fn sync_policy(settings: Res<AppSettings>, mut policy: ResMut<UpdatePolicy>) {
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
    mut git_requests: MessageReader<GitCheckForUpdatesRequest>,
    mut update_requests: MessageWriter<CheckUpdatesRequest>,
) {
    let requested = manual_requests.read().count() + git_requests.read().count();
    if requested > 0 {
        update_requests.write(CheckUpdatesRequest::default());
    }
}

fn project_status(
    status: Res<UpdateStatus>,
    mut state: Single<&mut UpdateState>,
    mut check_status: Single<&mut CurrentUpdateCheckStatus>,
) {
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
            **state = UpdateState::downloading(version, status.downloaded, status.total);
        }
        UpdatePhase::Installing => {
            let version = status.version.clone().unwrap_or_default();
            check_status.0 = UpdateCheckStatus::Installing {
                version: version.clone(),
            };
            **state = UpdateState::installing(version);
        }
        UpdatePhase::ReadyToRestart => {
            let version = status.version.clone().unwrap_or_default();
            check_status.0 = UpdateCheckStatus::Ready {
                version: version.clone(),
            };
            **state = UpdateState::ready(version);
        }
        UpdatePhase::UpToDate => {
            check_status.0 = UpdateCheckStatus::UpToDate;
        }
        UpdatePhase::Failed => {
            check_status.0 = UpdateCheckStatus::Failed;
            if !state.is_idle() && !state.is_ready() {
                **state = UpdateState::idle();
            }
        }
        UpdatePhase::Unavailable => {
            check_status.0 = UpdateCheckStatus::Unavailable;
        }
    }
}

#[cfg(test)]
mod tests {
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
        let mut endpoints = std::collections::BTreeMap::new();
        endpoints.insert(
            STABLE_CHANNEL.to_string(),
            "https://example.com/stable.json".to_string(),
        );
        endpoints.insert(
            PREVIEW_CHANNEL.to_string(),
            "https://example.com/preview.json".to_string(),
        );
        app.insert_resource(AppSettings {
            auto_update: false,
            update_channel: UpdateChannel::Preview,
            ..Default::default()
        })
        .add_message::<CheckForUpdatesRequest>()
        .add_message::<GitCheckForUpdatesRequest>()
        .add_plugins(UpdatePlugin {
            config: UpdateConfig {
                endpoints,
                current_version: "1.0.0".to_string(),
                ..UpdateConfig::default()
            },
        });
        app.world_mut().spawn(UpdateState::idle());
        app.world_mut().spawn(CurrentUpdateCheckStatus::default());

        app.update();

        let policy = app.world().resource::<UpdatePolicy>();
        assert_eq!(policy.active_channel, PREVIEW_CHANNEL);
        assert!(!policy.auto_check);

        *app.world_mut().resource_mut::<UpdateStatus>() = UpdateStatus {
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
            UpdateState::downloading("2.0.0".into(), 42, 100)
        );
        let mut statuses = app.world_mut().query::<&CurrentUpdateCheckStatus>();
        assert_eq!(
            statuses.single(app.world()).unwrap().0,
            UpdateCheckStatus::Downloading {
                version: "2.0.0".into(),
            }
        );

        *app.world_mut().resource_mut::<UpdateStatus>() = UpdateStatus {
            phase: UpdatePhase::Failed,
            error: Some("boom".into()),
            ..UpdateStatus::default()
        };
        app.update();
        let mut states = app.world_mut().query::<&UpdateState>();
        assert!(states.single(app.world()).unwrap().is_idle());
        let mut statuses = app.world_mut().query::<&CurrentUpdateCheckStatus>();
        assert_eq!(
            statuses.single(app.world()).unwrap().0,
            UpdateCheckStatus::Failed
        );

        *app.world_mut().resource_mut::<UpdateStatus>() = UpdateStatus {
            phase: UpdatePhase::ReadyToRestart,
            version: Some("2.0.0".into()),
            ..UpdateStatus::default()
        };
        app.update();
        let mut states = app.world_mut().query::<&UpdateState>();
        assert_eq!(
            *states.single(app.world()).unwrap(),
            UpdateState::ready("2.0.0".into())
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
