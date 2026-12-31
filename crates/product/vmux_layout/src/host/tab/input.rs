use crate::event::{
    TabActivateRequest, TabCloseRequest, TabCreateRequest, TabDropPlacement, TabReorderRequest,
};
use crate::{TabLayoutSpawnContent, TabLayoutSpawnRequest, host::swap::MoveSibling};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::{UiEvent, UiIpcEventPlugin};

use super::{CloseTabRequest, Tab, TabHandleSet};

pub(super) struct TabInputPlugin;

impl Plugin for TabInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CreateFromPageRequest>()
            .add_plugins(UiIpcEventPlugin::<(
                TabCreateRequest,
                TabCloseRequest,
                TabActivateRequest,
                TabReorderRequest,
            )>::default())
            .add_observer(request_create)
            .add_observer(request_close)
            .add_observer(request_activate)
            .add_observer(request_reorder)
            .add_systems(
                Update,
                create_from_page.in_set(TabHandleSet::CreateFromPage),
            );
    }
}

#[derive(Message, Clone, Copy)]
struct CreateFromPageRequest {
    origin: Entity,
}

fn request_create(
    trigger: On<UiEvent<TabCreateRequest>>,
    mut requests: MessageWriter<CreateFromPageRequest>,
) {
    requests.write(CreateFromPageRequest {
        origin: trigger.event_target(),
    });
}

fn create_from_page(
    mut requests: PopulatedMessageReader<CreateFromPageRequest>,
    scope: crate::window::WindowScope,
    hierarchy: crate::window::WindowHierarchy,
    spaces: Query<
        (
            &crate::space::EffectiveStartupDir,
            &vmux_contract::EffectiveStartupUrl,
        ),
        With<crate::space::Space>,
    >,
    tabs: Query<(), With<Tab>>,
    mut layout_requests: MessageWriter<TabLayoutSpawnRequest>,
) {
    for request in requests.read() {
        let Some(space) = scope.current_space(request.origin) else {
            continue;
        };
        let Some(window) = hierarchy.get(space) else {
            continue;
        };
        let Ok((startup_dir, startup_url)) = spaces.get(space) else {
            continue;
        };
        let content = if startup_url.0.is_empty() {
            TabLayoutSpawnContent::default()
        } else {
            TabLayoutSpawnContent::from((startup_url.0.clone(), None))
        };
        layout_requests.write(TabLayoutSpawnRequest {
            space,
            primary_window: window,
            name: Some(format!("Tab {}", tabs.iter().count() + 1)),
            startup_dir: startup_dir.0.clone(),
            content,
            clear_pending_stack: true,
            focus: true,
            retire_tab: None,
        });
    }
}

fn request_close(
    trigger: On<UiEvent<TabCloseRequest>>,
    tabs: Query<(Entity, &LastActivatedAt), (With<Tab>, Without<crate::presentation::Retiring>)>,
    scope: crate::window::WindowScope,
    active_tab_param: crate::stack::ActiveTabParam,
    mut close_requests: MessageWriter<CloseTabRequest>,
) {
    let origin = trigger.event_target();
    let active_tab = active_tab_param.get();
    let requested = trigger.event().payload.tab_id.as_deref();
    let target = match requested {
        Some(requested) => requested
            .parse()
            .ok()
            .and_then(Entity::try_from_bits)
            .filter(|&entity| {
                tabs.contains(entity) && scope.contains_current_space(origin, entity)
            }),
        None => active_tab.filter(|&tab| scope.contains_current_space(origin, tab)),
    };
    let Some(target) = target else { return };
    close_requests.write(CloseTabRequest { tab: target });
}

fn request_activate(
    trigger: On<UiEvent<TabActivateRequest>>,
    tabs: Query<(Entity, &LastActivatedAt), (With<Tab>, Without<crate::presentation::Retiring>)>,
    scope: crate::window::WindowScope,
    mut commands: Commands,
) {
    let origin = trigger.event_target();
    let Some(target) = trigger
        .event()
        .payload
        .tab_id
        .parse()
        .ok()
        .and_then(Entity::try_from_bits)
        .filter(|&entity| tabs.contains(entity) && scope.contains_current_space(origin, entity))
    else {
        return;
    };
    commands
        .entity(target)
        .insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
}

fn request_reorder(
    trigger: On<UiEvent<TabReorderRequest>>,
    tabs: Query<(Entity, &LastActivatedAt), (With<Tab>, Without<crate::presentation::Retiring>)>,
    scope: crate::window::WindowScope,
    child_of: Query<&ChildOf>,
    children_query: Query<&Children>,
    mut commands: Commands,
) {
    let origin = trigger.event_target();
    let request = &trigger.event().payload;
    let Some(source) = request
        .tab_id
        .parse()
        .ok()
        .and_then(Entity::try_from_bits)
        .filter(|&entity| tabs.contains(entity) && scope.contains_current_space(origin, entity))
    else {
        return;
    };
    let Some(target) = request
        .target_tab_id
        .parse()
        .ok()
        .and_then(Entity::try_from_bits)
        .filter(|&entity| tabs.contains(entity) && scope.contains_current_space(origin, entity))
    else {
        return;
    };
    if source == target {
        return;
    }
    let Ok(source_parent) = child_of.get(source) else {
        return;
    };
    let Ok(target_parent) = child_of.get(target) else {
        return;
    };
    if source_parent.parent() != target_parent.parent() {
        return;
    }
    let parent = source_parent.parent();
    let Ok(siblings) = children_query.get(parent) else {
        return;
    };
    let kind_positions = siblings
        .iter()
        .enumerate()
        .filter(|(_, entity)| tabs.contains(*entity))
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    let Some(from) = kind_positions
        .iter()
        .position(|&position| siblings[position] == source)
    else {
        return;
    };
    let Some(to) = kind_positions
        .iter()
        .position(|&position| siblings[position] == target)
    else {
        return;
    };
    let destination = match request.drop_placement {
        TabDropPlacement::Before if from < to => to.saturating_sub(1),
        TabDropPlacement::Before => to,
        TabDropPlacement::After if from < to => to,
        TabDropPlacement::After => to.saturating_add(1),
    }
    .min(kind_positions.len().saturating_sub(1));
    commands.queue(MoveSibling {
        parent,
        kind_positions,
        from,
        to: destination,
    });
}
