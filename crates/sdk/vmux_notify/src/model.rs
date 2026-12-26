use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(
    Component,
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
)]
pub struct NotificationId(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NotificationUrgency {
    Low,
    #[default]
    Normal,
    Critical,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NotificationPermission {
    #[default]
    Unknown,
    Granted,
    Denied,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NotificationPermissionState {
    pub status: NotificationPermission,
}

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NotificationBackend {
    #[default]
    Native,
    DryRun,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationDryRunLog {
    pub dispatched: Vec<ActiveNotification>,
    pub dismissed: Vec<NotificationId>,
    pub fail_next: Option<String>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveNotification {
    pub id: NotificationId,
    pub title: String,
    pub body: String,
    pub subtitle: Option<String>,
    pub urgency: NotificationUrgency,
    pub silent: bool,
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShowNotificationRequest {
    pub id: NotificationId,
    pub title: String,
    pub body: String,
    pub subtitle: Option<String>,
    pub urgency: NotificationUrgency,
    pub silent: bool,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DismissNotificationRequest {
    pub id: NotificationId,
}

#[derive(Message, Event, Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NotificationDelivered {
    pub id: NotificationId,
}

#[derive(Message, Event, Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NotificationClicked {
    pub id: NotificationId,
}

#[derive(Message, Event, Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NotificationDismissed {
    pub id: NotificationId,
}

#[derive(Message, Event, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationFailed {
    pub id: NotificationId,
    pub reason: String,
}

impl TryFrom<&ShowNotificationRequest> for ActiveNotification {
    type Error = String;

    fn try_from(request: &ShowNotificationRequest) -> Result<Self, Self::Error> {
        let title = request.title.trim();
        if title.is_empty() {
            return Err("notification title must not be empty".to_string());
        }
        let body = request.body.trim();
        if body.is_empty() {
            return Err("notification body must not be empty".to_string());
        }
        let subtitle = request
            .subtitle
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned);
        Ok(Self {
            id: request.id,
            title: title.to_string(),
            body: body.to_string(),
            subtitle,
            urgency: request.urgency,
            silent: request.silent,
        })
    }
}
