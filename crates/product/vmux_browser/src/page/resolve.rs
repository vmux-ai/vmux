use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_api::VmuxRoute;
use vmux_ecs::page::{HostHistory, PageMetadataCatalog};
use vmux_ecs::store::PageRestore;
use vmux_ecs::{
    PageNavigation, PageOpenHandled, PageOpenId, PageOpenRequest, PageOpenSet, PageOpenTarget,
    PageOpenTask,
};
use vmux_history::LastActivatedAt;
use vmux_layout::{
    pane::{Pane, PaneSplit},
    presentation::Retiring,
    stack::{LayoutFocus, Stack},
};

use crate::host::{PageOpenAwaitSnapshot, PageOpenResponse};

pub(super) struct PageResolvePlugin;

impl Plugin for PageResolvePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PageOpenRequest>()
            .add_message::<vmux_ecs::service::ServiceRequest>()
            .add_systems(
                Update,
                (handle_open_requests, discard_superseded_opens)
                    .chain()
                    .in_set(PageOpenSet::ResolveTarget),
            );
    }
}

fn handle_open_requests(
    mut reader: MessageReader<PageOpenRequest>,
    target: PageOpenTargetResolver,
    metadata: PageMetadataCatalog,
    restoring_stacks: Query<(), (With<Stack>, With<PageRestore>)>,
    histories: Query<(), With<HostHistory>>,
    real_time: Option<Res<Time<Real>>>,
    virtual_time: Option<Res<Time>>,
    mut service_requests: MessageWriter<vmux_ecs::service::ServiceRequest>,
    mut commands: Commands,
) {
    let now = real_time
        .as_deref()
        .map(|time| time.elapsed())
        .or_else(|| virtual_time.as_deref().map(|time| time.elapsed()))
        .unwrap_or_default();
    let mut restore_owners = bevy::ecs::entity::EntityHashMap::<Entity>::default();
    for request in reader.read() {
        let url =
            VmuxRoute::canonical(&request.url).unwrap_or_else(|| request.url.trim().to_string());
        let stack = match target.resolve(&request.target) {
            Ok(resolved) => match (resolved.existing, resolved.create_in) {
                (Some(stack), _) => stack,
                (None, Some(pane)) => {
                    let mut stack =
                        commands.spawn((Stack::bundle(), LastActivatedAt::now(), ChildOf(pane)));
                    stack.insert(metadata.metadata_for(&url, &url));
                    if let Some(previous) = resolved.previous {
                        stack.insert(vmux_layout::presentation::Transition::retain(previous));
                    }
                    stack.id()
                }
                (None, None) => continue,
            },
            Err(message) => {
                if let Some(response) =
                    PageOpenResponse::from_result(request.request_id, Err(message))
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
            PageNavigation::new(task.id),
            metadata.metadata_for(&task.url, &task.url),
        ));
        if !histories.contains(stack) {
            commands.entity(stack).insert(HostHistory::default());
        }
        let restoring = restoring_stacks.contains(stack);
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
    tasks: Query<(Entity, &PageOpenTask), Without<PageOpenHandled>>,
    stacks: Query<(), (With<Stack>, Without<Retiring>)>,
    navigations: Query<&PageNavigation>,
    mut commands: Commands,
    mut service_requests: MessageWriter<vmux_ecs::service::ServiceRequest>,
) {
    for (entity, task) in &tasks {
        let superseded = !stacks.contains(task.stack)
            || !navigations
                .get(task.stack)
                .is_ok_and(|navigation| vmux_ecs::PageNavigationOps(*navigation).matches(task.id));
        if superseded {
            if let Some(response) = PageOpenResponse::from_result(
                task.request_id,
                Err("page open superseded by a newer request".to_string()),
            ) {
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
    focus: vmux_layout::stack::FocusedStack<'w, 's>,
    layout: LayoutFocus<'w, 's>,
    parents: Query<'w, 's, &'static ChildOf>,
    panes: Query<'w, 's, Entity, (With<Pane>, Without<PaneSplit>)>,
    stacks: Query<'w, 's, Entity, (With<Stack>, Without<Retiring>)>,
    presentation: vmux_layout::presentation::Projection<'w, 's>,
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
        self.presentation.retained(stack).unwrap_or(stack)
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
            PageOpenTarget::NewStack => {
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
