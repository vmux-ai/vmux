use std::collections::HashMap;

use bevy_app::prelude::*;
use bevy_ecs::entity::EntityHashMap;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_time::prelude::*;
use vmux_api::{CanonicalRoute, VmuxRoute};
use vmux_contract::layout::pane::{
    Pane, PaneBundle, PaneSplit, PaneSplitBundle, PaneSplitDirection,
};
use vmux_contract::layout::stack::{FocusedStack, LayoutFocus, Stack, StackBundle};
use vmux_contract::layout::tab::Retiring;
use vmux_contract::layout::{PresentationTransition, SplitEntrance};
use vmux_contract::store::PageRestore;
use vmux_contract::{PageNavigation, PageOpenHandled, PageOpenTask};
use vmux_ecs::LastActivatedAt;
use vmux_ecs::page::{HostHistory, PageManifest, PageManifestMetadata};
use vmux_ecs::{PageOpenId, PageOpenRequest, PageOpenSet, PageOpenTarget};
use vmux_transport::ServiceRequest;

use crate::host::{PageOpenAwaitSnapshot, PageOpenResponse};

#[derive(Component, Clone, Copy, Debug)]
struct SplitColumnSlot {
    group: PageOpenId,
    index: usize,
}

#[derive(Message, Clone)]
struct PreparedOpenRequest {
    url: String,
    request_id: Option<[u8; 16]>,
    target: PreparedTarget,
}

#[derive(Clone)]
enum PreparedTarget {
    CreateIn {
        pane: Entity,
        previous_from: Option<Entity>,
    },
    Pending(PageOpenTarget),
}

#[derive(Message, Clone)]
struct ResolvedOpen {
    url: String,
    request_id: Option<[u8; 16]>,
    existing: Option<Entity>,
    create_in: Option<Entity>,
    previous: Option<Entity>,
}

#[derive(QueryData)]
struct ResolveNode {
    parent: Option<&'static ChildOf>,
    children: Option<&'static Children>,
    transition: Option<&'static PresentationTransition>,
    is_pane: Has<Pane>,
    is_split: Has<PaneSplit>,
    is_stack: Has<Stack>,
    is_retiring: Has<Retiring>,
}

#[derive(Message, Clone, Copy)]
struct SplitPaneInit {
    anchor: Entity,
    first: Entity,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ResolvePhase {
    Split,
    Select,
}

pub(super) struct PageResolvePlugin;

impl Plugin for PageResolvePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PageOpenRequest>()
            .add_message::<SplitPaneInit>()
            .add_message::<PreparedOpenRequest>()
            .add_message::<ResolvedOpen>()
            .add_message::<ServiceRequest>()
            .configure_sets(
                Update,
                (ResolvePhase::Split, ResolvePhase::Select)
                    .chain()
                    .in_set(PageOpenSet::ResolveTarget),
            )
            .add_systems(
                Update,
                (split_columns, attach_split_panes)
                    .chain()
                    .in_set(ResolvePhase::Split),
            )
            .add_systems(
                Update,
                (select_targets, enqueue_open_tasks, discard_superseded_opens)
                    .chain()
                    .in_set(ResolvePhase::Select),
            );
    }
}

fn split_columns(
    mut reader: PopulatedMessageReader<PageOpenRequest>,
    focus: FocusedStack,
    nodes: Query<ResolveNode>,
    slots: Query<(Entity, &SplitColumnSlot)>,
    mut commands: Commands,
) {
    let mut same_frame: HashMap<PageOpenId, Vec<Entity>> = HashMap::new();
    for request in reader.read() {
        let url = VmuxRoute::try_from(request.url.as_str())
            .ok()
            .map(|route| VmuxRoute::from(CanonicalRoute(&route)).to_string())
            .unwrap_or_else(|| request.url.trim().to_string());
        let (group, index, count) = match request.target {
            PageOpenTarget::SplitColumn {
                group,
                index,
                count,
            } if count > 1 => (group, index, count),
            _ => {
                commands.write_message(PreparedOpenRequest {
                    url,
                    request_id: request.request_id,
                    target: PreparedTarget::Pending(request.target.clone()),
                });
                continue;
            }
        };
        let existing_pane = same_frame
            .get(&group)
            .and_then(|panes| panes.get(index).or_else(|| panes.last()).copied())
            .or_else(|| {
                slots
                    .iter()
                    .find(|(_, slot)| slot.group == group && slot.index == index)
                    .map(|(pane, _)| pane)
            });
        if let Some(pane) = existing_pane {
            commands.entity(pane).remove::<SplitColumnSlot>();
            commands.write_message(PreparedOpenRequest {
                url,
                request_id: request.request_id,
                target: PreparedTarget::CreateIn {
                    pane,
                    previous_from: None,
                },
            });
            continue;
        }
        let Some(anchor) = focus
            .pane
            .filter(|pane| nodes.get(*pane).is_ok_and(|n| n.is_pane && !n.is_split))
        else {
            if let Ok(response) = ServiceRequest::try_from(PageOpenResponse(
                request.request_id,
                Err("page_open: no focused pane".to_string()),
            )) {
                commands.write_message(response);
            }
            continue;
        };
        let entrance = SplitEntrance {
            direction: PaneSplitDirection::Row,
            before: false,
        };
        let chosen_idx = index.min(count - 1);
        let mut panes = Vec::with_capacity(count);
        for slot_idx in 0..count {
            let activated = if slot_idx == 0 {
                LastActivatedAt(vmux_ecs::UnixMillis::now().0)
            } else {
                LastActivatedAt(0)
            };
            let mut entity = commands.spawn((PaneBundle::default(), activated, ChildOf(anchor)));
            if slot_idx > 0 {
                entity.insert(entrance);
            }
            if slot_idx != chosen_idx {
                entity.insert(SplitColumnSlot {
                    group,
                    index: slot_idx,
                });
            }
            panes.push(entity.id());
        }
        commands.write_message(SplitPaneInit {
            anchor,
            first: panes[0],
        });
        let chosen = panes[chosen_idx];
        same_frame.insert(group, panes);
        commands.write_message(PreparedOpenRequest {
            url,
            request_id: request.request_id,
            target: PreparedTarget::CreateIn {
                pane: chosen,
                previous_from: (chosen_idx == 0).then_some(chosen),
            },
        });
    }
}

fn attach_split_panes(
    mut inits: PopulatedMessageReader<SplitPaneInit>,
    nodes: Query<ResolveNode>,
    mut commands: Commands,
) {
    for init in inits.read() {
        if let Some(children) = nodes.get(init.anchor).ok().and_then(|node| node.children) {
            for entity in children.iter() {
                if nodes
                    .get(entity)
                    .is_ok_and(|n| n.is_stack && !n.is_retiring)
                {
                    commands.entity(entity).insert(ChildOf(init.first));
                }
            }
        }
        commands
            .entity(init.anchor)
            .insert(PaneSplitBundle::from(PaneSplitDirection::Row));
    }
}

fn select_targets(
    mut reader: PopulatedMessageReader<PreparedOpenRequest>,
    focus: FocusedStack,
    layout: LayoutFocus,
    nodes: Query<ResolveNode>,
    mut commands: Commands,
) {
    let is_pane = |pane: Entity| nodes.get(pane).is_ok_and(|n| n.is_pane && !n.is_split);
    let is_stack = |stack: Entity| nodes.get(stack).is_ok_and(|n| n.is_stack && !n.is_retiring);
    let reveal_previous = |pane: Entity| {
        layout.stack(pane).map(|mut current| {
            let mut visited = Vec::new();
            for _ in 0..32 {
                if visited.contains(&current) {
                    break;
                }
                visited.push(current);
                let Some(transition) = nodes.get(current).ok().and_then(|n| n.transition) else {
                    break;
                };
                current = transition.outgoing;
            }
            current
        })
    };
    for request in reader.read() {
        let resolved: Result<(Option<Entity>, Option<Entity>, Option<Entity>), String> =
            match request.target {
                PreparedTarget::CreateIn {
                    pane,
                    previous_from,
                } => Ok((None, Some(pane), previous_from.and_then(reveal_previous))),
                PreparedTarget::Pending(PageOpenTarget::ActiveStack) => {
                    if let Some(stack) = focus.stack.filter(|stack| is_stack(*stack)) {
                        Ok((Some(stack), None, None))
                    } else if let Some(pane) = focus.pane.filter(|pane| is_pane(*pane)) {
                        Ok((None, Some(pane), reveal_previous(pane)))
                    } else {
                        Err("page_open: no focused stack or pane".to_string())
                    }
                }
                PreparedTarget::Pending(
                    PageOpenTarget::NewStack | PageOpenTarget::SplitColumn { .. },
                ) => match focus.pane.filter(|pane| is_pane(*pane)) {
                    Some(pane) => Ok((None, Some(pane), reveal_previous(pane))),
                    None => Err("page_open: no focused pane".to_string()),
                },
                PreparedTarget::Pending(PageOpenTarget::Stack(stack)) => is_stack(stack)
                    .then_some((Some(stack), None, None))
                    .ok_or_else(|| "page_open: target stack does not exist".to_string()),
                PreparedTarget::Pending(PageOpenTarget::ContainingStack(mut current)) => loop {
                    if is_stack(current) {
                        break Ok((Some(current), None, None));
                    }
                    let Some(parent) = nodes.get(current).ok().and_then(|n| n.parent) else {
                        break Err("page_open: target has no containing stack".to_string());
                    };
                    current = parent.parent();
                },
                PreparedTarget::Pending(PageOpenTarget::ActiveStackInPane(pane)) => {
                    if !is_pane(pane) {
                        Err("page_open: target pane does not exist".to_string())
                    } else if let Some(stack) = layout.stack(pane) {
                        Ok((Some(stack), None, None))
                    } else {
                        Ok((None, Some(pane), reveal_previous(pane)))
                    }
                }
                PreparedTarget::Pending(PageOpenTarget::NewStackInPane(pane)) => {
                    if !is_pane(pane) {
                        Err("page_open: target pane does not exist".to_string())
                    } else {
                        Ok((None, Some(pane), reveal_previous(pane)))
                    }
                }
            };
        match resolved {
            Ok((existing, create_in, previous)) => {
                commands.write_message(ResolvedOpen {
                    url: request.url.clone(),
                    request_id: request.request_id,
                    existing,
                    create_in,
                    previous,
                });
            }
            Err(message) => {
                if let Ok(response) =
                    ServiceRequest::try_from(PageOpenResponse(request.request_id, Err(message)))
                {
                    commands.write_message(response);
                }
            }
        }
    }
}

fn enqueue_open_tasks(
    mut reader: PopulatedMessageReader<ResolvedOpen>,
    manifests: Query<&PageManifest>,
    stack_flags: Query<(Has<Stack>, Has<PageRestore>, Has<HostHistory>)>,
    real_time: Option<Res<Time<Real>>>,
    virtual_time: Option<Res<Time>>,
    mut commands: Commands,
) {
    let now = real_time
        .as_deref()
        .map(Time::elapsed)
        .or_else(|| virtual_time.as_deref().map(Time::elapsed))
        .unwrap_or_default();
    let mut restore_owners = EntityHashMap::<Entity>::default();
    for request in reader.read() {
        let stack = match (request.existing, request.create_in) {
            (Some(stack), _) => stack,
            (None, Some(pane)) => {
                let mut stack = commands.spawn((
                    StackBundle::default(),
                    LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                    ChildOf(pane),
                ));
                stack.insert(
                    PageManifestMetadata::from((
                        manifests.iter(),
                        request.url.as_str(),
                        request.url.as_str(),
                    ))
                    .0,
                );
                if let Some(previous) = request.previous {
                    stack.insert(PresentationTransition::from(previous));
                }
                stack.id()
            }
            (None, None) => continue,
        };
        let task = PageOpenTask {
            id: PageOpenId::new(),
            stack,
            url: request.url.clone(),
            request_id: request.request_id,
        };
        commands.entity(stack).insert((
            PageNavigation(task.id),
            PageManifestMetadata::from((manifests.iter(), task.url.as_str(), task.url.as_str())).0,
        ));
        let (is_stack, has_restore, has_history) =
            stack_flags.get(stack).unwrap_or((false, false, false));
        if !has_history {
            commands.entity(stack).insert(HostHistory::default());
        }
        let restoring = is_stack && has_restore;
        if restoring {
            commands.entity(stack).remove::<PageRestore>();
        }
        let task_entity = commands.spawn(task).id();
        if request.request_id.is_some() {
            commands
                .entity(task_entity)
                .insert(PageOpenAwaitSnapshot { started: now });
        }
        if restoring {
            if let Some(previous) = restore_owners.insert(stack, task_entity) {
                commands.entity(previous).remove::<PageRestore>();
            }
            commands.entity(task_entity).insert(PageRestore);
        }
    }
}

fn discard_superseded_opens(
    tasks: Populated<(Entity, &PageOpenTask), Without<PageOpenHandled>>,
    stacks: Query<(), (With<Stack>, Without<Retiring>)>,
    navigations: Query<&PageNavigation>,
    mut commands: Commands,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for (entity, task) in &tasks {
        let superseded = !stacks.contains(task.stack)
            || !navigations
                .get(task.stack)
                .is_ok_and(|navigation| navigation.0 == task.id);
        if superseded {
            if let Ok(response) = ServiceRequest::try_from(PageOpenResponse(
                task.request_id,
                Err("page open superseded by a newer request".to_string()),
            )) {
                service_requests.write(response);
            }
            commands.entity(entity).despawn();
        }
    }
}
