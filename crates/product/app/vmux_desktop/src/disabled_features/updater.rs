use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_setting::event::{CheckForUpdatesRequest, CurrentUpdateCheckStatus, UpdateCheckStatus};

pub(crate) struct UpdaterDisabledPlugin;

impl Plugin for UpdaterDisabledPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostStartup, mark_unavailable)
            .add_systems(Update, reject_checks);
    }
}

fn mark_unavailable(mut status: Single<&mut CurrentUpdateCheckStatus>) {
    status.0 = UpdateCheckStatus::Unavailable;
}

fn reject_checks(
    mut requests: MessageReader<CheckForUpdatesRequest>,
    mut status: Single<&mut CurrentUpdateCheckStatus>,
) {
    if requests.read().count() > 0 {
        status.0 = UpdateCheckStatus::Unavailable;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::Messages;

    #[test]
    fn update_requests_fail_in_disabled_builds() {
        let mut app = App::new();
        app.add_message::<CheckForUpdatesRequest>()
            .add_systems(Update, reject_checks);
        app.world_mut().spawn(CurrentUpdateCheckStatus::default());
        app.world_mut()
            .resource_mut::<Messages<CheckForUpdatesRequest>>()
            .write(CheckForUpdatesRequest);

        app.update();

        let mut statuses = app.world_mut().query::<&CurrentUpdateCheckStatus>();
        assert_eq!(
            statuses.single(app.world()).unwrap().0,
            UpdateCheckStatus::Unavailable
        );
    }
}
