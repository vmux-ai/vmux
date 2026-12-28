use std::collections::{HashMap, HashSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::NonSendMarker;
use vmux_ecs::channel::MessageSender;

use super::TraySet;
use super::model::{
    CreateTrayRequest, IconImage, InjectTrayMenuClick, RemoveTrayRequest, SetIconImageRequest,
    TrayBackend, TrayHandleGuard, TrayIcon, TrayId, TrayRecordedAction, TrayRecordedActions,
    UpdateTrayRequest,
};
use crate::platform::tray::{TrayIconImageApplied, TrayUpdated};

pub(crate) struct LifecyclePlugin;

impl Plugin for LifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            create
                .pipe(record_actions)
                .in_set(TraySet::Create)
                .run_if(on_message::<CreateTrayRequest>),
        )
        .add_systems(
            Update,
            (
                update
                    .pipe(record_actions)
                    .run_if(on_message::<UpdateTrayRequest>),
                set_icon_image.run_if(on_message::<SetIconImageRequest>),
            )
                .chain()
                .in_set(TraySet::Update),
        )
        .add_systems(
            Update,
            remove
                .pipe(record_actions)
                .in_set(TraySet::Remove)
                .run_if(on_message::<RemoveTrayRequest>),
        );
    }
}

fn create(
    _main_thread: NonSendMarker,
    mut commands: Commands,
    mut requests: MessageReader<CreateTrayRequest>,
    backend: Res<TrayBackend>,
    sender: Res<MessageSender<InjectTrayMenuClick>>,
    mut existing: Query<(
        Entity,
        &mut TrayIcon,
        Option<&IconImage>,
        Option<&mut TrayHandleGuard>,
    )>,
) -> Vec<TrayRecordedAction> {
    let mut actions = Vec::new();
    let mut pending: HashMap<TrayId, (Entity, TrayIcon, TrayHandleGuard)> = HashMap::new();
    for request in requests.read() {
        let Ok(next_icon) = TrayIcon::try_from(request) else {
            continue;
        };
        if let Some((entity, mut icon, image, guard)) = existing
            .iter_mut()
            .find(|(_, icon, _, _)| icon.id == next_icon.id)
        {
            *icon = next_icon;
            match *backend {
                TrayBackend::Headless => actions.push(TrayRecordedAction::Update {
                    id: icon.id.clone(),
                    tooltip: icon.tooltip.clone(),
                    title: icon.title.clone(),
                    icon_name: icon.icon_name.clone(),
                    visible: icon.visible,
                    menu: icon.menu.clone(),
                }),
                TrayBackend::Native => {
                    if let Some(mut guard) = guard
                        && let Some(handle) = guard.handle.as_mut()
                    {
                        let _ = TrayUpdated::from((handle, &*icon, image));
                    } else {
                        let created = TrayHandleGuard::from((&*icon, image, &*sender));
                        if created.handle.is_some() {
                            commands.entity(entity).insert(created);
                        }
                    }
                }
            }
            continue;
        }
        if let Some((_, icon, guard)) = pending.get_mut(&next_icon.id) {
            *icon = next_icon;
            match *backend {
                TrayBackend::Headless => actions.push(TrayRecordedAction::Update {
                    id: icon.id.clone(),
                    tooltip: icon.tooltip.clone(),
                    title: icon.title.clone(),
                    icon_name: icon.icon_name.clone(),
                    visible: icon.visible,
                    menu: icon.menu.clone(),
                }),
                TrayBackend::Native => {
                    if let Some(native) = guard.handle.as_mut() {
                        let _ = TrayUpdated::from((native, &*icon, None));
                    } else {
                        *guard = TrayHandleGuard::from((&*icon, None, &*sender));
                    }
                }
            }
            continue;
        }
        let native = match *backend {
            TrayBackend::Headless => {
                actions.push(TrayRecordedAction::Create {
                    id: next_icon.id.clone(),
                    tooltip: next_icon.tooltip.clone(),
                    title: next_icon.title.clone(),
                    icon_name: next_icon.icon_name.clone(),
                    visible: next_icon.visible,
                    menu: next_icon.menu.clone(),
                });
                TrayHandleGuard { handle: None }
            }
            TrayBackend::Native => TrayHandleGuard::from((&next_icon, None, &*sender)),
        };
        let entity = commands.spawn_empty().id();
        pending.insert(next_icon.id.clone(), (entity, next_icon, native));
    }
    for (_, (entity, icon, guard)) in pending {
        let mut entity_commands = commands.entity(entity);
        entity_commands.insert(icon);
        if guard.handle.is_some() {
            entity_commands.insert(guard);
        }
    }
    actions
}

fn update(
    _main_thread: NonSendMarker,
    mut requests: MessageReader<UpdateTrayRequest>,
    backend: Res<TrayBackend>,
    mut trays: Query<(
        &mut TrayIcon,
        Option<&IconImage>,
        Option<&mut TrayHandleGuard>,
    )>,
) -> Vec<TrayRecordedAction> {
    let mut actions = Vec::new();
    for request in requests.read() {
        let Some((mut icon, image, guard)) =
            trays.iter_mut().find(|(icon, _, _)| icon.id == request.id)
        else {
            continue;
        };
        if let Some(tooltip) = &request.tooltip {
            icon.tooltip.clone_from(tooltip);
        }
        if let Some(title) = &request.title {
            icon.title.clone_from(title);
        }
        if let Some(visible) = request.visible {
            icon.visible = visible;
        }
        if let Some(menu) = &request.menu {
            icon.menu.clone_from(menu);
        }
        match *backend {
            TrayBackend::Headless => actions.push(TrayRecordedAction::Update {
                id: icon.id.clone(),
                tooltip: icon.tooltip.clone(),
                title: icon.title.clone(),
                icon_name: icon.icon_name.clone(),
                visible: icon.visible,
                menu: icon.menu.clone(),
            }),
            TrayBackend::Native => {
                if let Some(mut guard) = guard
                    && let Some(handle) = guard.handle.as_mut()
                {
                    let _ = TrayUpdated::from((handle, &*icon, image));
                }
            }
        }
    }
    actions
}

fn set_icon_image(
    _main_thread: NonSendMarker,
    mut commands: Commands,
    mut requests: MessageReader<SetIconImageRequest>,
    backend: Res<TrayBackend>,
    mut trays: Query<(Entity, &TrayIcon, Option<&mut TrayHandleGuard>)>,
) {
    for request in requests.read() {
        let Ok(validated) = IconImage::try_from(&request.image) else {
            continue;
        };
        let Some((entity, _, guard)) = trays.iter_mut().find(|(_, icon, _)| icon.id == request.id)
        else {
            continue;
        };
        if *backend == TrayBackend::Native
            && let Some(mut guard) = guard
            && let Some(handle) = guard.handle.as_mut()
        {
            let _ = TrayIconImageApplied::from((handle, &validated));
        }
        commands.entity(entity).insert(validated);
    }
}

fn remove(
    _main_thread: NonSendMarker,
    mut commands: Commands,
    mut requests: MessageReader<RemoveTrayRequest>,
    backend: Res<TrayBackend>,
    trays: Query<(Entity, &TrayIcon)>,
) -> Vec<TrayRecordedAction> {
    let mut actions = Vec::new();
    let mut removed_entities = HashSet::new();
    for request in requests.read() {
        for (entity, icon) in &trays {
            if icon.id != request.id || !removed_entities.insert(entity) {
                continue;
            }
            commands.entity(entity).despawn();
            if *backend == TrayBackend::Headless {
                actions.push(TrayRecordedAction::Remove {
                    id: icon.id.clone(),
                });
            }
        }
    }
    actions
}

fn record_actions(
    In(actions): In<Vec<TrayRecordedAction>>,
    mut recorded: Single<&mut TrayRecordedActions>,
) {
    recorded.actions.extend(actions);
}
