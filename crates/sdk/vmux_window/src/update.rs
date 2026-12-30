use std::collections::BTreeMap;
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use url::Url;
pub use vmux_ecs::CheckUpdatesRequest;
use vmux_ecs::channel::ChannelSender;
use vmux_ecs::time::DeadlinePlugin;
use vmux_ecs::{AsyncIoTaskPlugin, AsyncIoTaskSet};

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
            AsyncIoTaskPlugin::<ManifestOutcome>::default(),
            AsyncIoTaskPlugin::<DownloadOutcome>::default(),
            AsyncIoTaskPlugin::<InstallOutcome>::default(),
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
                .after(AsyncIoTaskSet::all()),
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
