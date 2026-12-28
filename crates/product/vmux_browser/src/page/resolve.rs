use std::collections::HashMap;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::VmuxRoute;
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

use crate::host::{PageOpenAwaitSnapshot, PageOpenResponse};

#[derive(Component, Clone, Copy, Debug)]
struct SplitColumnSlot {
    group: PageOpenId,
    index: usize,
}

pub(super) struct PageResolvePlugin;

impl Plugin for PageResolvePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PageOpenRequest>()
            .add_message::<vmux_transport::ServiceRequest>()
            .add_systems(
                Update,
                (handle_open_requests, discard_superseded_opens)
                    .chain()
                    .in_set(PageOpenSet::ResolveTarget),
            );
    }
}

fn handle_open_requests(
    mut reader: PopulatedMessageReader<PageOpenRequest>,
    target: PageOpenTargetResolver,
    mut split_columns: SplitColumnResolver,
    manifests: Query<&PageManifest>,
    stack_flags: Query<(Has<Stack>, Has<PageRestore>, Has<HostHistory>)>,
    time: super::PageClock,
    mut service_requests: MessageWriter<vmux_transport::ServiceRequest>,
    mut commands: Commands,
) {
    let now = time.uptime();
    let mut restore_owners = bevy_ecs::entity::EntityHashMap::<Entity>::default();
    let mut split_groups: HashMap<PageOpenId, Vec<Entity>> = HashMap::new();
    for request in reader.read() {
        let url =
            VmuxRoute::canonical(&request.url).unwrap_or_else(|| request.url.trim().to_string());
        let resolved = match request.target {
            PageOpenTarget::SplitColumn {
                group,
                index,
                count,
            } if count > 1 => {
                split_columns.resolve(group, index, count, &target, &mut split_groups)
            }
            _ => target.resolve(&request.target),
        };
        let stack = match resolved {
            Ok(resolved) => match (resolved.existing, resolved.create_in) {
                (Some(stack), _) => stack,
                (None, Some(pane)) => {
                    let mut stack = commands.spawn((
                        StackBundle::default(),
                        LastActivatedAt::now(),
                        ChildOf(pane),
                    ));
                    stack.insert(
                        PageManifestMetadata::from((manifests.iter(), url.as_str(), url.as_str()))
                            .0,
                    );
                    if let Some(previous) = resolved.previous {
                        stack.insert(PresentationTransition::from(previous));
                    }
                    stack.id()
                }
                (None, None) => continue,
            },
            Err(message) => {
                if let Some(response) =
                    PageOpenResponse(request.request_id).service_request(Err(message))
                {
                    service_requests.write(response);
                }
                continue;
            }
        };
        let task = PageOpenTask {
            id: PageOpenId::new(),
            stack,
            url,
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
    mut service_requests: MessageWriter<vmux_transport::ServiceRequest>,
) {
    for (entity, task) in &tasks {
        let superseded = !stacks.contains(task.stack)
            || !navigations
                .get(task.stack)
                .is_ok_and(|navigation| navigation.0 == task.id);
        if superseded {
            if let Some(response) = PageOpenResponse(task.request_id)
                .service_request(Err("page open superseded by a newer request".to_string()))
            {
                service_requests.write(response);
            }
            commands.entity(entity).despawn();
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ResolvedOpenTarget {
    pub(super) existing: Option<Entity>,
    pub(super) create_in: Option<Entity>,
    pub(super) previous: Option<Entity>,
}

impl ResolvedOpenTarget {
    fn existing(stack: Entity) -> Self {
        Self {
            existing: Some(stack),
            create_in: None,
            previous: None,
        }
    }

    fn create_in(pane: Entity, previous: Option<Entity>) -> Self {
        Self {
            existing: None,
            create_in: Some(pane),
            previous,
        }
    }
}

#[derive(SystemParam)]
pub(super) struct PageOpenTargetResolver<'w, 's> {
    focus: FocusedStack<'w, 's>,
    layout: LayoutFocus<'w, 's>,
    parents: Query<'w, 's, &'static ChildOf>,
    panes: Query<'w, 's, Entity, (With<Pane>, Without<PaneSplit>)>,
    stacks: Query<'w, 's, Entity, (With<Stack>, Without<Retiring>)>,
    transitions: Query<'w, 's, &'static PresentationTransition>,
}

impl PageOpenTargetResolver<'_, '_> {
    fn create_in(&self, pane: Entity) -> ResolvedOpenTarget {
        let previous = self
            .layout
            .stack(pane)
            .map(|stack| self.reveal_previous(stack));
        ResolvedOpenTarget::create_in(pane, previous)
    }

    fn reveal_previous(&self, stack: Entity) -> Entity {
        let mut current = stack;
        let mut visited = Vec::new();
        for _ in 0..32 {
            if visited.contains(&current) {
                break;
            }
            visited.push(current);
            let Ok(transition) = self.transitions.get(current) else {
                break;
            };
            current = transition.outgoing;
        }
        current
    }

    pub(super) fn resolve(&self, target: &PageOpenTarget) -> Result<ResolvedOpenTarget, String> {
        match *target {
            PageOpenTarget::ActiveStack => {
                if let Some(stack) = self
                    .focus
                    .stack
                    .filter(|stack| self.stacks.contains(*stack))
                {
                    return Ok(ResolvedOpenTarget::existing(stack));
                }
                let Some(pane) = self.focus.pane.filter(|pane| self.panes.contains(*pane)) else {
                    return Err("page_open: no focused stack or pane".to_string());
                };
                Ok(self.create_in(pane))
            }
            PageOpenTarget::NewStack | PageOpenTarget::SplitColumn { .. } => {
                let Some(pane) = self.focus.pane.filter(|pane| self.panes.contains(*pane)) else {
                    return Err("page_open: no focused pane".to_string());
                };
                Ok(self.create_in(pane))
            }
            PageOpenTarget::Stack(stack) => self
                .stacks
                .contains(stack)
                .then_some(ResolvedOpenTarget::existing(stack))
                .ok_or_else(|| "page_open: target stack does not exist".to_string()),
            PageOpenTarget::ContainingStack(entity) => self
                .containing_stack(entity)
                .map(ResolvedOpenTarget::existing),
            PageOpenTarget::ActiveStackInPane(pane) => {
                if !self.panes.contains(pane) {
                    return Err("page_open: target pane does not exist".to_string());
                }
                Ok(match self.layout.stack(pane) {
                    Some(stack) => ResolvedOpenTarget::existing(stack),
                    None => self.create_in(pane),
                })
            }
            PageOpenTarget::NewStackInPane(pane) => {
                if !self.panes.contains(pane) {
                    return Err("page_open: target pane does not exist".to_string());
                }
                Ok(self.create_in(pane))
            }
        }
    }

    fn containing_stack(&self, entity: Entity) -> Result<Entity, String> {
        let mut current = entity;
        loop {
            if self.stacks.contains(current) {
                return Ok(current);
            }
            let Ok(parent) = self.parents.get(current) else {
                return Err("page_open: target has no containing stack".to_string());
            };
            current = parent.parent();
        }
    }
}

#[derive(SystemParam)]
struct SplitColumnResolver<'w, 's> {
    commands: Commands<'w, 's>,
    children: Query<'w, 's, &'static Children>,
    slots: Query<'w, 's, (Entity, &'static SplitColumnSlot)>,
}

impl SplitColumnResolver<'_, '_> {
    fn resolve(
        &mut self,
        group: PageOpenId,
        index: usize,
        count: usize,
        target: &PageOpenTargetResolver,
        same_frame: &mut HashMap<PageOpenId, Vec<Entity>>,
    ) -> Result<ResolvedOpenTarget, String> {
        if let Some(panes) = same_frame.get(&group)
            && let Some(&pane) = panes.get(index).or_else(|| panes.last())
        {
            self.commands.entity(pane).remove::<SplitColumnSlot>();
            return Ok(ResolvedOpenTarget::create_in(pane, None));
        }
        if let Some((pane, _)) = self
            .slots
            .iter()
            .find(|(_, slot)| slot.group == group && slot.index == index)
        {
            self.commands.entity(pane).remove::<SplitColumnSlot>();
            return Ok(ResolvedOpenTarget::create_in(pane, None));
        }
        let Some(anchor) = target
            .focus
            .pane
            .filter(|pane| target.panes.contains(*pane))
        else {
            return Err("page_open: no focused pane".to_string());
        };
        let existing_tabs: Vec<Entity> = self
            .children
            .get(anchor)
            .map(|children| {
                children
                    .iter()
                    .filter(|entity| target.stacks.contains(*entity))
                    .collect()
            })
            .unwrap_or_default();
        let anchor_previous = target
            .layout
            .stack(anchor)
            .map(|stack| target.reveal_previous(stack));
        let now = LastActivatedAt::now().0;
        let entrance = SplitEntrance {
            direction: PaneSplitDirection::Row,
            before: false,
        };
        let first = self
            .commands
            .spawn((PaneBundle::default(), LastActivatedAt(now), ChildOf(anchor)))
            .id();
        let second = self
            .commands
            .spawn((
                PaneBundle::default(),
                LastActivatedAt(0),
                entrance,
                ChildOf(anchor),
            ))
            .id();
        for tab in existing_tabs {
            self.commands.entity(tab).insert(ChildOf(first));
        }
        self.commands
            .entity(anchor)
            .insert(PaneSplitBundle::from(PaneSplitDirection::Row));
        let mut panes = vec![first, second];
        for _ in 2..count {
            let extra = self
                .commands
                .spawn((
                    PaneBundle::default(),
                    LastActivatedAt(0),
                    entrance,
                    ChildOf(anchor),
                ))
                .id();
            panes.push(extra);
        }
        let chosen_idx = index.min(panes.len() - 1);
        for (slot_idx, &pane) in panes.iter().enumerate() {
            if slot_idx != chosen_idx {
                self.commands.entity(pane).insert(SplitColumnSlot {
                    group,
                    index: slot_idx,
                });
            }
        }
        let chosen = panes[chosen_idx];
        same_frame.insert(group, panes);
        let previous = (chosen_idx == 0).then_some(anchor_previous).flatten();
        Ok(ResolvedOpenTarget::create_in(chosen, previous))
    }
}
