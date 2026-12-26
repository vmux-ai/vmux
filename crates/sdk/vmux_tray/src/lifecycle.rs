use std::collections::{HashMap, HashSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use crate::TraySet;
use crate::model::{
    CreateTrayRequest, RemoveTrayRequest, TrayBackend, TrayHandleGuard, TrayIcon, TrayId,
    TrayRecordedAction, TrayRecordedActions, UpdateTrayRequest,
};
use crate::platform::{Host, NativeTrayHandle, TrayPlatform};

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
            update
                .pipe(record_actions)
                .in_set(TraySet::Update)
                .run_if(on_message::<UpdateTrayRequest>),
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
    mut commands: Commands,
    mut requests: MessageReader<CreateTrayRequest>,
    backend: Res<TrayBackend>,
    mut existing: Query<(Entity, &mut TrayIcon, Option<&mut TrayHandleGuard>)>,
) -> Vec<TrayRecordedAction> {
    let mut actions = Vec::new();
    let mut pending: HashMap<TrayId, (Entity, TrayIcon, Option<NativeTrayHandle>)> = HashMap::new();
    for request in requests.read() {
        let Ok(next_icon) = TrayIcon::try_from(request) else {
            continue;
        };
        if let Some((entity, mut icon, guard)) = existing
            .iter_mut()
            .find(|(_, icon, _)| icon.id == next_icon.id)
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
                        Host::update_tray(handle, &icon);
                    } else if let Some(handle) = Host::create_tray(&icon) {
                        commands.entity(entity).insert(TrayHandleGuard {
                            handle: Some(handle),
                        });
                    }
                }
            }
            continue;
        }
        if let Some((_, icon, handle)) = pending.get_mut(&next_icon.id) {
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
                    if let Some(native) = handle.as_mut() {
                        Host::update_tray(native, icon);
                    } else {
                        *handle = Host::create_tray(icon);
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
                None
            }
            TrayBackend::Native => Host::create_tray(&next_icon),
        };
        let entity = commands.spawn_empty().id();
        pending.insert(next_icon.id.clone(), (entity, next_icon, native));
    }
    for (_, (entity, icon, native)) in pending {
        let mut entity_commands = commands.entity(entity);
        entity_commands.insert(icon);
        if let Some(handle) = native {
            entity_commands.insert(TrayHandleGuard {
                handle: Some(handle),
            });
        }
    }
    actions
}

fn update(
    mut requests: MessageReader<UpdateTrayRequest>,
    backend: Res<TrayBackend>,
    mut trays: Query<(&mut TrayIcon, Option<&mut TrayHandleGuard>)>,
) -> Vec<TrayRecordedAction> {
    let mut actions = Vec::new();
    for request in requests.read() {
        let Some((mut icon, guard)) = trays.iter_mut().find(|(icon, _)| icon.id == request.id)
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
                    Host::update_tray(handle, &icon);
                }
            }
        }
    }
    actions
}

fn remove(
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
