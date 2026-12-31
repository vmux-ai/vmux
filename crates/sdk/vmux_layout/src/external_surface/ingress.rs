use std::collections::{HashMap, HashSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use crate::{
    Pane, PaneId, PaneSize, PaneSplit, PaneSplitDirection, SelectRequest, WorkspaceZoomed,
};

use super::{
    ActivateExternalSurface, ExternalAppId, ExternalSurfaceId, ExternalSurfacePane,
    ExternalSurfaceSet, ExternalSurfaceState, FullscreenSurfaceRequest, MapExternalSurface,
    UnmapExternalSurface, UpdateExternalSurfaceAppId, UpdateExternalSurfaceTitle,
};

pub(super) struct ExternalSurfaceIngressPlugin;

impl Plugin for ExternalSurfaceIngressPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                IngressPhase::Map,
                IngressPhase::Metadata,
                IngressPhase::State,
                IngressPhase::Unmap,
            )
                .chain()
                .in_set(ExternalSurfaceSet::Ingress),
        )
        .add_systems(
            Update,
            (map, ApplyDeferred).chain().in_set(IngressPhase::Map),
        )
        .add_systems(
            Update,
            (update_title, update_app_id)
                .chain()
                .in_set(IngressPhase::Metadata),
        )
        .add_systems(
            Update,
            (request_fullscreen, activate)
                .chain()
                .in_set(IngressPhase::State),
        )
        .add_systems(
            Update,
            (unmap, ApplyDeferred).chain().in_set(IngressPhase::Unmap),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum IngressPhase {
    Map,
    Metadata,
    State,
    Unmap,
}

fn map(
    mut requests: PopulatedMessageReader<MapExternalSurface>,
    existing_surfaces: Query<&ExternalSurfaceId>,
    nodes: Query<(Has<Pane>, Option<&PaneSplit>)>,
    children: Query<&Children>,
    parents: Query<&ChildOf>,
    mut select: MessageWriter<SelectRequest>,
    mut commands: Commands,
) {
    let mut mapped_ids: HashSet<ExternalSurfaceId> = existing_surfaces.iter().copied().collect();
    let mut batch_slots: HashMap<Entity, (Entity, Option<PaneSplitDirection>)> = HashMap::new();

    for request in requests.read() {
        if !mapped_ids.insert(request.surface_id) {
            continue;
        }
        let Ok((parent_is_pane, parent_split)) = nodes.get(request.parent) else {
            continue;
        };
        let direction = request.split_direction.unwrap_or(PaneSplitDirection::Row);
        let existing_slot = batch_slots.get(&request.parent).copied().or_else(|| {
            (!parent_is_pane).then(|| {
                children.get(request.parent).ok()?.iter().find_map(|child| {
                    let (is_pane, split) = nodes.get(child).ok()?;
                    is_pane.then_some((child, split.map(|s| s.direction)))
                })
            })?
        });
        let grandparent = parents.get(request.parent).ok().map(ChildOf::parent);
        let wrap = match (parent_is_pane, parent_split.is_some(), existing_slot) {
            (true, true, _) | (true, false, Some(_)) | (false, _, None) => None,
            (true, false, None) => Some((request.parent, grandparent)),
            (false, _, Some((split, Some(existing_dir))))
                if request.split_direction.is_none() || existing_dir == direction =>
            {
                batch_slots.insert(request.parent, (split, Some(existing_dir)));
                None
            }
            (false, _, Some((existing, _))) => Some((existing, Some(request.parent))),
        };
        let container = if let Some((reparent, split_parent)) = wrap {
            let split = commands
                .spawn((Pane, PaneSplit { direction }, PaneSize::default()))
                .id();
            if let Some(split_parent) = split_parent {
                commands.entity(split).insert(ChildOf(split_parent));
            }
            commands.entity(reparent).insert(ChildOf(split));
            batch_slots.insert(request.parent, (split, Some(direction)));
            split
        } else if let Some(&(slot, Some(_))) = batch_slots.get(&request.parent) {
            slot
        } else {
            request.parent
        };
        let pane = commands
            .spawn((
                Pane,
                PaneId(format!("external-surface-{}", request.surface_id.0)),
                PaneSize::default(),
                Name::new(request.title.clone()),
                ChildOf(container),
            ))
            .id();
        if container == request.parent && !parent_is_pane {
            batch_slots.insert(request.parent, (pane, None));
        }
        commands.spawn((
            request.surface_id,
            request.kind,
            request.app_id.clone(),
            request.initial_bounds,
            ExternalSurfaceState::Mapped,
            ExternalSurfacePane(pane),
            Name::new(request.title.clone()),
        ));
        if request.activate {
            let root = if parent_is_pane && parent_split.is_none() && grandparent.is_none() {
                container
            } else {
                let mut current = request.parent;
                while nodes.get(current).is_ok_and(|(is_pane, _)| is_pane) {
                    let Ok(parent) = parents.get(current) else {
                        break;
                    };
                    current = parent.parent();
                }
                current
            };
            select.write(SelectRequest { root, pane });
        }
    }
}

fn unmap(
    mut requests: PopulatedMessageReader<UnmapExternalSurface>,
    surfaces: Query<(Entity, &ExternalSurfaceId, &ExternalSurfacePane)>,
    panes: Query<Option<&PaneSplit>, With<Pane>>,
    children: Query<&Children>,
    parents: Query<&ChildOf>,
    mut commands: Commands,
) {
    let requested: HashSet<ExternalSurfaceId> =
        requests.read().map(|request| request.surface_id).collect();

    let mut panes_to_remove = HashSet::new();
    for (surface_entity, surface_id, link) in &surfaces {
        if !requested.contains(surface_id) {
            continue;
        }
        commands.entity(surface_entity).despawn();
        if panes.contains(link.0) {
            panes_to_remove.insert(link.0);
        }
    }

    let mut inspected_splits = HashSet::new();
    for &pane in &panes_to_remove {
        if let Ok(parent_rel) = parents.get(pane) {
            let parent = parent_rel.parent();
            if panes.get(parent).is_ok_and(|split| split.is_some())
                && inspected_splits.insert(parent)
                && let Ok(kids) = children.get(parent)
            {
                let survivors: Vec<Entity> = kids
                    .iter()
                    .filter(|child| panes.contains(*child) && !panes_to_remove.contains(child))
                    .collect();
                if survivors.len() == 1 {
                    if let Ok(grandparent) = parents.get(parent) {
                        commands
                            .entity(survivors[0])
                            .insert(ChildOf(grandparent.parent()));
                        commands.entity(parent).despawn();
                    }
                } else if survivors.is_empty() {
                    commands.entity(parent).despawn();
                }
            }
        }
        commands.entity(pane).despawn();
    }
}

fn update_title(
    mut requests: PopulatedMessageReader<UpdateExternalSurfaceTitle>,
    surfaces: Query<(Entity, &ExternalSurfaceId, &ExternalSurfacePane)>,
    panes: Query<(), With<Pane>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        for (surface_entity, surface_id, link) in &surfaces {
            if *surface_id != request.surface_id {
                continue;
            }
            commands
                .entity(surface_entity)
                .insert(Name::new(request.title.clone()));
            if panes.contains(link.0) {
                commands
                    .entity(link.0)
                    .insert(Name::new(request.title.clone()));
            }
        }
    }
}

fn update_app_id(
    mut requests: PopulatedMessageReader<UpdateExternalSurfaceAppId>,
    mut surfaces: Query<(&ExternalSurfaceId, &mut ExternalAppId)>,
) {
    for request in requests.read() {
        for (surface_id, mut app_id) in &mut surfaces {
            if *surface_id == request.surface_id {
                *app_id = request.app_id.clone();
            }
        }
    }
}

fn request_fullscreen(
    mut requests: PopulatedMessageReader<FullscreenSurfaceRequest>,
    mut surfaces: Query<(
        &ExternalSurfaceId,
        &ExternalSurfacePane,
        &mut ExternalSurfaceState,
    )>,
    zoomed: Query<&WorkspaceZoomed, With<Pane>>,
) {
    for request in requests.read() {
        for (surface_id, link, mut state) in &mut surfaces {
            if *surface_id != request.surface_id || *state == ExternalSurfaceState::Closing {
                continue;
            }
            if request.fullscreen {
                *state = ExternalSurfaceState::Fullscreen;
            } else if *state == ExternalSurfaceState::Fullscreen {
                let is_zoomed = zoomed.get(link.0).is_ok_and(|value| value.0);
                *state = if is_zoomed {
                    ExternalSurfaceState::Maximized
                } else {
                    ExternalSurfaceState::Mapped
                };
            }
        }
    }
}

fn activate(
    mut requests: PopulatedMessageReader<ActivateExternalSurface>,
    surfaces: Query<(&ExternalSurfaceId, &ExternalSurfacePane)>,
    panes: Query<(), With<Pane>>,
    parents: Query<&ChildOf>,
    mut select: MessageWriter<SelectRequest>,
) {
    for request in requests.read() {
        for (surface_id, link) in &surfaces {
            if *surface_id != request.surface_id || !panes.contains(link.0) {
                continue;
            }
            let mut root = link.0;
            while panes.contains(root) {
                let Ok(parent) = parents.get(root) else {
                    break;
                };
                root = parent.parent();
            }
            select.write(SelectRequest { root, pane: link.0 });
        }
    }
}
