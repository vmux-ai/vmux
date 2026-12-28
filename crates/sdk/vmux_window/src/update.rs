use std::collections::BTreeMap;
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use url::Url;
pub use vmux_ecs::CheckUpdatesRequest;
use vmux_ecs::channel::ChannelSender;
use vmux_ecs::time::DeadlinePlugin;
use vmux_ecs::{IoTaskPlugin, IoTaskSet};

#[cfg(test)]
use schedule::UpdateSchedule;

mod minisign;
mod schedule;
#[path = "storage.rs"]
mod storage;
#[cfg(test)]
mod tests;
mod transfer;

#[derive(Clone, Debug, Default)]
pub struct UpdatePlugin {
    pub config: UpdateConfig,
}

impl UpdatePlugin {
    pub fn new(config: UpdateConfig) -> Self {
        Self { config }
    }
}

impl Plugin for UpdatePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<UpdatePollDeadline>::default(),
            IoTaskPlugin::<ManifestOutcome>::default(),
            IoTaskPlugin::<DownloadOutcome>::default(),
            IoTaskPlugin::<InstallOutcome>::default(),
        ))
        .add_message::<CheckUpdatesRequest>()
        .configure_sets(
            Update,
            (
                UpdateSet::Progress,
                UpdateSet::Apply,
                UpdateSet::Schedule,
                UpdateSet::Transfer,
            )
                .chain()
                .after(IoTaskSet::all()),
        )
        .add_plugins((schedule::SchedulePlugin, transfer::TransferPlugin));
        let existing_config = app
            .world_mut()
            .query_filtered::<Entity, With<UpdateConfig>>()
            .iter(app.world())
            .next();
        if let Some(entity) = existing_config {
            if let Some(mut config) = app.world_mut().get_mut::<UpdateConfig>(entity) {
                *config = self.config.clone();
            }
        } else {
            app.world_mut()
                .spawn((Name::new("Update config"), self.config.clone()));
        }
        if app
            .world_mut()
            .query_filtered::<Entity, With<UpdatePolicy>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Update policy"), UpdatePolicy::default()));
        }
        if app
            .world_mut()
            .query_filtered::<Entity, With<UpdateStatus>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Update status"), UpdateStatus::default()));
        }
    }
}

#[vmux_ecs::system_set]
pub enum UpdateSet {
    Progress,
    Apply,
    Schedule,
    Transfer,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct UpdateConfig {
    pub endpoints: BTreeMap<String, String>,
    pub pubkey: String,
    pub initial_delay: Duration,
    pub poll_interval: Duration,
    pub current_version: String,
}

pub(crate) struct UpdateEndpoint(pub(crate) Url);

impl TryFrom<&str> for UpdateEndpoint {
    type Error = String;

    fn try_from(endpoint: &str) -> Result<Self, Self::Error> {
        let url: Url = endpoint
            .parse()
            .map_err(|error| format!("bad endpoint URL: {error}"))?;
        if url.scheme() != "https" {
            return Err("update endpoint URL must use https".to_string());
        }
        Ok(Self(url))
    }
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self {
            endpoints: BTreeMap::new(),
            pubkey: String::new(),
            initial_delay: Duration::from_secs(5),
            poll_interval: Duration::from_secs(3600),
            current_version: String::new(),
        }
    }
}

impl UpdateConfig {
    pub fn new(current_version: impl Into<String>) -> Self {
        Self {
            current_version: current_version.into(),
            ..Self::default()
        }
    }

    pub fn with_endpoint(mut self, channel: impl Into<String>, url: impl Into<String>) -> Self {
        self.endpoints.insert(channel.into(), url.into());
        self
    }

    pub fn with_pubkey(mut self, pubkey: impl Into<String>) -> Self {
        self.pubkey = pubkey.into();
        self
    }

    pub fn with_initial_delay(mut self, initial_delay: Duration) -> Self {
        self.initial_delay = initial_delay;
        self
    }

    pub fn with_poll_interval(mut self, poll_interval: Duration) -> Self {
        self.poll_interval = poll_interval;
        self
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct UpdatePolicy {
    pub active_channel: String,
    pub auto_check: bool,
}

impl Default for UpdatePolicy {
    fn default() -> Self {
        Self {
            active_channel: "stable".to_string(),
            auto_check: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpdatePhase {
    #[default]
    Idle,
    Checking,
    Downloading,
    Installing,
    ReadyToRestart,
    UpToDate,
    Failed,
    Unavailable,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateStatus {
    pub phase: UpdatePhase,
    pub version: Option<String>,
    pub downloaded: u64,
    pub total: u64,
    pub error: Option<String>,
}

impl UpdateStatus {
    pub fn idle() -> Self {
        Self::default()
    }

    pub fn checking() -> Self {
        Self {
            phase: UpdatePhase::Checking,
            ..Self::default()
        }
    }

    pub fn downloading(version: String, downloaded: u64, total: u64) -> Self {
        Self {
            phase: UpdatePhase::Downloading,
            version: Some(version),
            downloaded,
            total,
            error: None,
        }
    }

    pub fn installing(version: String) -> Self {
        Self {
            phase: UpdatePhase::Installing,
            version: Some(version),
            ..Self::default()
        }
    }

    pub fn ready_to_restart(version: String) -> Self {
        Self {
            phase: UpdatePhase::ReadyToRestart,
            version: Some(version),
            ..Self::default()
        }
    }

    pub fn up_to_date() -> Self {
        Self {
            phase: UpdatePhase::UpToDate,
            ..Self::default()
        }
    }

    pub fn failed(error: String) -> Self {
        Self {
            phase: UpdatePhase::Failed,
            error: Some(error),
            ..Self::default()
        }
    }

    pub fn unavailable() -> Self {
        Self {
            phase: UpdatePhase::Unavailable,
            ..Self::default()
        }
    }
}

struct UpdatePollDeadline;

#[derive(Component)]
pub(super) struct UpdateChecker {
    pub(super) sender: ChannelSender<UpdateStatus>,
    pub(super) next_poll_delay: Duration,
    pub(super) poll_due: bool,
    pub(super) done: bool,
    pub(super) in_flight: bool,
    pub(super) channel: Option<String>,
    pub(super) pending_manual: Option<(bool, Option<String>)>,
}

#[derive(Component)]
pub(super) struct PendingManifestCheck {
    pub(super) current_version: String,
    pub(super) endpoint: String,
    pub(super) pubkey: String,
}

#[derive(Component)]
pub(super) struct PendingDownload {
    pub(super) version: String,
    pub(super) url: Url,
    pub(super) signature: String,
    pub(super) pubkey: String,
}

#[derive(Component)]
pub(super) struct PendingInstall {
    pub(super) version: String,
    pub(super) archive: Vec<u8>,
    pub(super) signature: String,
    pub(super) pubkey: String,
}

pub(super) struct UpdateRelease {
    pub(super) version: String,
    pub(super) url: Url,
    pub(super) signature: String,
}

#[derive(Component)]
pub(super) struct ManifestOutcome(pub(super) Option<UpdateRelease>);

#[derive(Component)]
pub(super) struct DownloadOutcome(pub(super) Vec<u8>);

#[derive(Component)]
pub(super) struct InstallOutcome(pub(super) String);
