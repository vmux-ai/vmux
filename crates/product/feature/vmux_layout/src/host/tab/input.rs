use crate::event::{TabActivateRequest, TabCloseRequest, TabCreateRequest, TabReorderRequest};
use crate::{TabLayoutSpawnContent, TabLayoutSpawnRequest, host::swap::SiblingOrder};
use bevy::ecs::system::{Commands, SystemParam};
use bevy::prelude::*;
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
    mut requests: MessageReader<CreateFromPageRequest>,
    scope: crate::window::WindowScope,
    hierarchy: crate::window::WindowHierarchy,
    spaces: Query<
        (
            &crate::space::EffectiveStartupDir,
            &vmux_ecs::EffectiveStartupUrl,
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
            TabLayoutSpawnContent::startup_url_or_prompt()
        } else {
            TabLayoutSpawnContent::url(startup_url.0.clone(), None)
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
    targets: TabTargets,
    active_tab_param: crate::stack::ActiveTabParam,
    mut close_requests: MessageWriter<CloseTabRequest>,
) {
    let active_tab = active_tab_param.get();
    let requested = trigger.event().payload.tab_id.as_deref();
    let target = match requested {
        Some(requested) => targets.resolve(requested, trigger.event_target()),
        None => active_tab.filter(|tab| {
            targets
                .scope
                .contains_current_space(trigger.event_target(), *tab)
        }),
    };
    let Some(target) = target else { return };
    close_requests.write(CloseTabRequest { tab: target });
}

fn request_activate(
    trigger: On<UiEvent<TabActivateRequest>>,
    targets: TabTargets,
    mut commands: Commands,
) {
    let Some(target) = targets.resolve(&trigger.event().payload.tab_id, trigger.event_target())
    else {
        return;
    };
    commands.entity(target).insert(LastActivatedAt::now());
}

fn request_reorder(
    trigger: On<UiEvent<TabReorderRequest>>,
    targets: TabTargets,
    child_of: Query<&ChildOf>,
    mut order: SiblingOrder,
) {
    let request = &trigger.event().payload;
    let Some(source) = targets.resolve(&request.tab_id, trigger.event_target()) else {
        return;
    };
    let Some(target) = targets.resolve(&request.target_tab_id, trigger.event_target()) else {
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
    let (kind_positions, from, to) = {
        let Ok(siblings) = order.children.get(parent) else {
            return;
        };
        let kind_positions = siblings
            .iter()
            .enumerate()
            .filter(|(_, entity)| targets.tabs.contains(*entity))
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        let Some(from) = SiblingOrder::index(source, siblings, &kind_positions) else {
            return;
        };
        let Some(to) = SiblingOrder::index(target, siblings, &kind_positions) else {
            return;
        };
        (kind_positions, from, to)
    };
    let destination = request
        .drop_placement
        .destination(from, to, kind_positions.len());
    order.move_to(parent, &kind_positions, from, destination);
}

#[derive(SystemParam)]
struct TabTargets<'w, 's> {
    tabs: Query<
        'w,
        's,
        (Entity, &'static LastActivatedAt),
        (With<Tab>, Without<crate::presentation::Retiring>),
    >,
    scope: crate::window::WindowScope<'w, 's>,
}

impl TabTargets<'_, '_> {
    fn resolve(&self, id: &str, origin: Entity) -> Option<Entity> {
        let entity = Entity::try_from_bits(id.parse().ok()?)?;
        (self.tabs.contains(entity) && self.scope.contains_current_space(origin, entity))
            .then_some(entity)
    }
}
