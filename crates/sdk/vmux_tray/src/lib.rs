use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::channel::AsyncChannelPlugin;

pub use model::{
    CreateTrayRequest, IconImage, InjectTrayIconClick, InjectTrayMenuClick, RemoveTrayRequest,
    SetIconImageRequest, TrayBackend, TrayHandleGuard, TrayIcon, TrayIconClicked, TrayId,
    TrayMenuItemClicked, TrayMenuItemId, TrayMenuItemKind, TrayRecordedAction, TrayRecordedActions,
    UpdateTrayRequest,
};

mod dispatch;
mod lifecycle;
mod model;
mod platform;

pub struct TrayPlugin;

#[derive(Resource, Default)]
struct Installed;

#[vmux_ecs::system_set]
pub enum TraySet {
    Create,
    Update,
    Dispatch,
    Remove,
}

impl Plugin for TrayPlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<Installed>() {
            return;
        }
        app.init_resource::<Installed>()
            .init_resource::<TrayBackend>()
            .add_plugins(AsyncChannelPlugin::message::<InjectTrayMenuClick>())
            .add_message::<CreateTrayRequest>()
            .add_message::<UpdateTrayRequest>()
            .add_message::<SetIconImageRequest>()
            .add_message::<RemoveTrayRequest>()
            .add_message::<TrayIconClicked>()
            .add_message::<TrayMenuItemClicked>()
            .add_message::<InjectTrayIconClick>()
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

    fn is_unique(&self) -> bool {
        false
    }
}
