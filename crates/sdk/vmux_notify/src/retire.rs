use std::collections::HashSet;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use crate::NotifySet;
use crate::dispatch::PendingNotification;
use crate::model::{
    ActiveNotification, DismissNotificationRequest, NotificationBackend, NotificationClicked,
    NotificationDismissed, NotificationDryRunLog, NotificationId,
};

pub(crate) struct RetirePlugin;

impl Plugin for RetirePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_clicked)
            .add_systems(
                Update,
                dismiss
                    .in_set(NotifySet::Retire)
                    .run_if(on_message::<DismissNotificationRequest>),
            )
            .add_systems(
                Update,
                click
                    .in_set(NotifySet::Retire)
                    .run_if(on_message::<NotificationClicked>),
            );
    }
}

fn dismiss(
    mut commands: Commands,
    mut requests: MessageReader<DismissNotificationRequest>,
    backend: Res<NotificationBackend>,
    mut dry_run: Single<&mut NotificationDryRunLog>,
    active: Query<(Entity, &ActiveNotification)>,
    pending: Query<(Entity, &PendingNotification)>,
    mut dismissed: MessageWriter<NotificationDismissed>,
) {
    let mut requested = Vec::new();
    let mut seen = HashSet::new();
    for request in requests.read() {
        if seen.insert(request.id) {
            requested.push(request.id);
        }
    }
    let mut removed_ids = HashSet::new();
    for (entity, notification) in &active {
        if seen.contains(&notification.id) {
            commands.entity(entity).try_despawn();
            removed_ids.insert(notification.id);
        }
    }
    for (entity, notification) in &pending {
        if seen.contains(&notification.0.id) {
            commands.entity(entity).try_despawn();
            removed_ids.insert(notification.0.id);
        }
    }
    for id in requested {
        if removed_ids.contains(&id) {
            if *backend == NotificationBackend::DryRun {
                dry_run.dismissed.push(id);
            }
            dismissed.write(NotificationDismissed { id });
            commands.trigger(NotificationDismissed { id });
        }
    }
}

fn click(
    mut commands: Commands,
    mut clicked: MessageReader<NotificationClicked>,
    active: Query<(Entity, &ActiveNotification)>,
) {
    let clicked_ids: Vec<NotificationId> = clicked.read().map(|event| event.id).collect();
    for id in clicked_ids {
        for (entity, notification) in &active {
            if notification.id == id {
                commands.entity(entity).try_despawn();
            }
        }
        commands.trigger(NotificationClicked { id });
    }
}

fn on_clicked(
    trigger: On<NotificationClicked>,
    mut commands: Commands,
    active: Query<(Entity, &ActiveNotification)>,
) {
    let id = trigger.event().id;
    for (entity, notification) in &active {
        if notification.id == id {
            commands.entity(entity).try_despawn();
        }
    }
}
