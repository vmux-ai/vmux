use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_job::{BlockingTaskPlugin, JobSet};

pub use model::{
    ActiveNotification, DismissNotificationRequest, NotificationBackend, NotificationClicked,
    NotificationDelivered, NotificationDismissed, NotificationDryRunLog, NotificationFailed,
    NotificationId, NotificationPermission, NotificationPermissionState, NotificationUrgency,
    ShowNotificationRequest,
};

use crate::platform::notify::PlatformNotifyPlugin;

pub(crate) mod dispatch;
pub(crate) mod model;
mod retire;

pub struct NotifyPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NotifySet {
    Admit,
    Collect,
    Retire,
}

impl Plugin for NotifyPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(BlockingTaskPlugin::<dispatch::DeliveryOutcome>::default())
            .init_resource::<NotificationBackend>()
            .add_message::<ShowNotificationRequest>()
            .add_message::<DismissNotificationRequest>()
            .add_message::<NotificationDelivered>()
            .add_message::<NotificationClicked>()
            .add_message::<NotificationDismissed>()
            .add_message::<NotificationFailed>()
            .configure_sets(
                Update,
                (
                    NotifySet::Admit.before(JobSet::Submit),
                    NotifySet::Collect.in_set(JobSet::Apply),
                    NotifySet::Retire.after(NotifySet::Collect),
                ),
            )
            .add_plugins((
                dispatch::DispatchPlugin,
                PlatformNotifyPlugin,
                retire::RetirePlugin,
            ));
        if app
            .world_mut()
            .query::<&NotificationPermissionState>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Notification permission state"),
                NotificationPermissionState::default(),
            ));
        }
        if app
            .world_mut()
            .query_filtered::<Entity, With<NotificationDryRunLog>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Notification dry-run log"),
                NotificationDryRunLog::default(),
            ));
        }
    }
}
