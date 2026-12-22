use std::collections::HashSet;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationBundle, OperationState};
use vmux_job::{Job, JobRequest, JobResult, Lane};

use crate::NotifySet;
use crate::model::{
    ActiveNotification, NotificationBackend, NotificationDelivered, NotificationDryRunLog,
    NotificationFailed, NotificationId, NotificationPermission, NotificationPermissionState,
    NotificationUrgency, ShowNotificationRequest,
};
use crate::platform::{Host, NotifyPlatform};

pub(crate) struct DispatchPlugin;

impl Plugin for DispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, admit.in_set(NotifySet::Admit))
            .add_systems(Update, collect.in_set(NotifySet::Collect));
    }
}

#[derive(Component, Clone, Debug)]
pub(crate) struct PendingNotification(pub(crate) ActiveNotification);

#[derive(Clone, Debug)]
pub(crate) struct DeliverNotificationJob {
    pub(crate) title: String,
    pub(crate) body: String,
    pub(crate) subtitle: Option<String>,
    pub(crate) urgency: NotificationUrgency,
    pub(crate) silent: bool,
}

impl From<&ActiveNotification> for DeliverNotificationJob {
    fn from(notification: &ActiveNotification) -> Self {
        Self {
            title: notification.title.clone(),
            body: notification.body.clone(),
            subtitle: notification.subtitle.clone(),
            urgency: notification.urgency,
            silent: notification.silent,
        }
    }
}

impl Job for DeliverNotificationJob {
    type Output = Result<(), String>;

    fn run(self) -> Self::Output {
        Host::deliver(&self)
    }

    fn lane(&self) -> Lane {
        Lane::Short
    }
}

type ExistingNotifications<'w, 's> = Query<
    'w,
    's,
    &'static NotificationId,
    Or<(With<ActiveNotification>, With<PendingNotification>)>,
>;

type CompletedDeliveries<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PendingNotification,
        &'static OperationState,
        &'static JobResult<DeliverNotificationJob>,
    ),
>;

#[allow(clippy::too_many_arguments)]
fn admit(
    mut commands: Commands,
    mut requests: MessageReader<ShowNotificationRequest>,
    permission: Res<NotificationPermissionState>,
    backend: Res<NotificationBackend>,
    mut dry_run: ResMut<NotificationDryRunLog>,
    existing: ExistingNotifications,
    mut delivered: MessageWriter<NotificationDelivered>,
    mut failed: MessageWriter<NotificationFailed>,
) {
    let mut known_ids: HashSet<NotificationId> = existing.iter().copied().collect();
    for request in requests.read() {
        if permission.status == NotificationPermission::Denied {
            let reason = "notification permission denied".to_string();
            failed.write(NotificationFailed {
                id: request.id,
                reason: reason.clone(),
            });
            commands.trigger(NotificationFailed {
                id: request.id,
                reason,
            });
            continue;
        }
        if known_ids.contains(&request.id) {
            let reason = "duplicate active notification id".to_string();
            failed.write(NotificationFailed {
                id: request.id,
                reason: reason.clone(),
            });
            commands.trigger(NotificationFailed {
                id: request.id,
                reason,
            });
            continue;
        }
        let validated = match ActiveNotification::try_from(request) {
            Ok(notification) => notification,
            Err(reason) => {
                failed.write(NotificationFailed {
                    id: request.id,
                    reason: reason.clone(),
                });
                commands.trigger(NotificationFailed {
                    id: request.id,
                    reason,
                });
                continue;
            }
        };
        let id = validated.id;
        match *backend {
            NotificationBackend::DryRun => {
                if let Some(reason) = dry_run.fail_next.take() {
                    failed.write(NotificationFailed {
                        id,
                        reason: reason.clone(),
                    });
                    commands.trigger(NotificationFailed { id, reason });
                    continue;
                }
                known_ids.insert(id);
                dry_run.dispatched.push(validated.clone());
                commands.spawn((id, validated));
                delivered.write(NotificationDelivered { id });
                commands.trigger(NotificationDelivered { id });
            }
            NotificationBackend::Native => {
                known_ids.insert(id);
                let job = DeliverNotificationJob::from(&validated);
                commands.spawn((
                    OperationBundle::named("deliver-notification"),
                    id,
                    PendingNotification(validated),
                    JobRequest(job),
                ));
            }
        }
    }
}

fn collect(
    mut commands: Commands,
    completed: CompletedDeliveries,
    mut delivered: MessageWriter<NotificationDelivered>,
    mut failed: MessageWriter<NotificationFailed>,
) {
    for (entity, pending, state, result) in &completed {
        commands.entity(entity).despawn();
        if *state == OperationState::Canceled {
            continue;
        }
        let id = pending.0.id;
        match &result.0 {
            Ok(Ok(())) => {
                commands.spawn((id, pending.0.clone()));
                delivered.write(NotificationDelivered { id });
                commands.trigger(NotificationDelivered { id });
            }
            Ok(Err(reason)) | Err(reason) => {
                failed.write(NotificationFailed {
                    id,
                    reason: reason.clone(),
                });
                commands.trigger(NotificationFailed {
                    id,
                    reason: reason.clone(),
                });
            }
        }
    }
}
