use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

pub use model::{
    CreateTrayRequest, InjectTrayIconClick, InjectTrayMenuClick, RemoveTrayRequest, TrayBackend,
    TrayHandleGuard, TrayIcon, TrayIconClicked, TrayId, TrayMenuItemClicked, TrayMenuItemId,
    TrayMenuItemKind, TrayRecordedAction, TrayRecordedActions, UpdateTrayRequest,
};

mod dispatch;
mod lifecycle;
mod model;
mod platform;

pub struct TrayPlugin;

#[vmux_ecs::system_set]
pub enum TraySet {
    Create,
    Update,
    Dispatch,
    Remove,
}

impl Plugin for TrayPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TrayBackend>()
            .add_message::<CreateTrayRequest>()
            .add_message::<UpdateTrayRequest>()
            .add_message::<RemoveTrayRequest>()
            .add_message::<TrayIconClicked>()
            .add_message::<TrayMenuItemClicked>()
            .add_message::<InjectTrayIconClick>()
            .add_message::<InjectTrayMenuClick>()
            .configure_sets(
                Update,
                (
                    TraySet::Create,
                    TraySet::Update,
                    TraySet::Dispatch,
                    TraySet::Remove,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                ApplyDeferred.after(TraySet::Create).before(TraySet::Update),
            )
            .add_plugins((lifecycle::LifecyclePlugin, dispatch::DispatchPlugin));
        if app
            .world_mut()
            .query_filtered::<Entity, With<TrayRecordedActions>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Tray recorded actions"),
                TrayRecordedActions::default(),
            ));
        }
    }
}
