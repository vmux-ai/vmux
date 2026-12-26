use std::ops::Deref;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{Commands, Entity, Query, Res, Resource, With};
use bevy_window::{CursorIcon, SystemCursorIcon, Window};
use vmux_channel::{ChannelReceiver, ChannelSender};

pub(super) struct SystemCursorIconPlugin;

impl Plugin for SystemCursorIconPlugin {
    fn build(&self, app: &mut App) {
        let (tx, rx) = ChannelSender::unbounded();
        app.insert_resource(SystemCursorIconSender(tx))
            .insert_resource(SystemCursorIconReceiver(rx.0))
            .add_systems(Update, update_cursor_icon);
    }
}

#[derive(Resource, Debug)]
pub(crate) struct SystemCursorIconSender(ChannelSender<SystemCursorIcon>);

impl Deref for SystemCursorIconSender {
    type Target = ChannelSender<SystemCursorIcon>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Resource, Debug)]
pub(crate) struct SystemCursorIconReceiver(pub(crate) ChannelReceiver<SystemCursorIcon>);

fn update_cursor_icon(
    mut commands: Commands,
    cursor_icon_receiver: Res<SystemCursorIconReceiver>,
    windows: Query<Entity, With<Window>>,
) {
    while let Some(cursor_icon) = cursor_icon_receiver.0.try_recv() {
        for window in windows.iter() {
            commands
                .entity(window)
                .try_insert(CursorIcon::System(cursor_icon));
        }
    }
}
