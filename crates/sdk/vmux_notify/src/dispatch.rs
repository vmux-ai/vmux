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
        app.add_systems(
            Update,
            admit
                .pipe(apply_deliveries)
                .in_set(NotifySet::Admit)
                .run_if(on_message::<ShowNotificationRequest>),
        )
        .add_systems(
            Update,
            collect
                .pipe(apply_deliveries)
                .in_set(NotifySet::Collect)
                .run_if(any_with_component::<JobResult<DeliverNotificationJob>>),
        );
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

fn admit(
    mut commands: Commands,
    mut requests: MessageReader<ShowNotificationRequest>,
    permission: Res<NotificationPermissionState>,
    backend: Res<NotificationBackend>,
    mut dry_run: ResMut<NotificationDryRunLog>,
    existing: ExistingNotifications,
) -> Vec<Result<ActiveNotification, NotificationFailed>> {
    let mut known_ids: HashSet<NotificationId> = existing.iter().copied().collect();
    let mut outcomes = Vec::new();
    for request in requests.read() {
        if permission.status == NotificationPermission::Denied {
            outcomes.push(Err(NotificationFailed {
                id: request.id,
                reason: "notification permission denied".to_string(),
            }));
            continue;
        }
        if known_ids.contains(&request.id) {
            outcomes.push(Err(NotificationFailed {
                id: request.id,
                reason: "duplicate active notification id".to_string(),
            }));
            continue;
        }
        let validated = match ActiveNotification::try_from(request) {
            Ok(notification) => notification,
            Err(reason) => {
                outcomes.push(Err(NotificationFailed {
                    id: request.id,
                    reason,
                }));
                continue;
            }
        };
        let id = validated.id;
        match *backend {
            NotificationBackend::DryRun => {
                if let Some(reason) = dry_run.fail_next.take() {
                    outcomes.push(Err(NotificationFailed { id, reason }));
                    continue;
                }
                known_ids.insert(id);
                dry_run.dispatched.push(validated.clone());
                outcomes.push(Ok(validated));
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
    outcomes
}

fn collect(
    mut commands: Commands,
    completed: CompletedDeliveries,
) -> Vec<Result<ActiveNotification, NotificationFailed>> {
    let mut outcomes = Vec::new();
    for (entity, pending, state, result) in &completed {
        commands.entity(entity).despawn();
        if *state == OperationState::Canceled {
            continue;
        }
        match &result.0 {
            Ok(Ok(())) => outcomes.push(Ok(pending.0.clone())),
            Ok(Err(reason)) | Err(reason) => outcomes.push(Err(NotificationFailed {
                id: pending.0.id,
                reason: reason.clone(),
            })),
        }
    }
    outcomes
}

fn apply_deliveries(
    In(outcomes): In<Vec<Result<ActiveNotification, NotificationFailed>>>,
    mut commands: Commands,
    mut delivered: MessageWriter<NotificationDelivered>,
    mut failed: MessageWriter<NotificationFailed>,
) {
    for outcome in outcomes {
        match outcome {
            Ok(notification) => {
                let id = notification.id;
                commands.spawn((id, notification));
                delivered.write(NotificationDelivered { id });
                commands.trigger(NotificationDelivered { id });
            }
            Err(failure) => {
                failed.write(failure.clone());
                commands.trigger(failure);
            }
        }
    }
}
