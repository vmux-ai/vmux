use std::collections::HashSet;
use std::convert::Infallible;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::{SystemParam, SystemState};
use bevy_window::PrimaryWindow;
use vmux_contract::{ArchivedPage, SplitAxis, TabCommandSet};
use vmux_ecs::LastActivatedAt;
use vmux_ecs::page::ArchiveCaptureRequest;
use vmux_ecs::{Active, CreatedAt, Order, UnixMillis};

use super::TabArchiveLayout;
use super::topology;
use crate::host::command::LayoutRequestSet;
use crate::pane::{Pane, PaneId, PaneSize, PaneSplit, PaneSplitDirection};
use crate::presentation::{Retiring, Transition};
use crate::space::SpaceId;
use crate::stack::{ActiveTabParam, CloseStackSet, Stack, StackCommandSet};
use crate::tab::{CloseTabRequest, Tab, TabClosed, TabHierarchy};
use crate::{TabLayoutSpawnContent, TabLayoutSpawnRequest};

pub(super) struct TabClosePlugin;

impl Plugin for TabClosePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            admit_closes
                .after(TabCommandSet)
                .after(StackCommandSet)
                .after(CloseStackSet)
                .in_set(LayoutRequestSet::Handle),
        )
        .add_systems(
            Update,
            (capture, finish_tabs)
                .chain()
                .in_set(super::CaptureLateSet)
                .after(admit_closes)
                .in_set(LayoutRequestSet::Handle),
        );
    }
}

#[derive(Component)]
struct PendingTabClose {
    retire: bool,
}

#[derive(Component)]
struct TabCaptureIntent {
    tab: Entity,
}

#[derive(SystemParam)]
struct TabCloseLayout<'w, 's> {
    active_tab: ActiveTabParam<'w, 's>,
    hierarchy: TabHierarchy<'w, 's>,
    tabs: Query<'w, 's, &'static Tab>,
    retiring: Query<'w, 's, (), With<Retiring>>,
    transitions: Query<'w, 's, (Entity, &'static Transition, Has<Active>)>,
    surfaces: Query<'w, 's, (), With<crate::Browser>>,
    archive: TabArchiveLayout<'w, 's>,
    primary_window: Query<'w, 's, Entity, With<PrimaryWindow>>,
    layout_requests: MessageWriter<'w, TabLayoutSpawnRequest>,
    commands: Commands<'w, 's>,
}

impl TabCloseLayout<'_, '_> {
    fn retained(&self, selected: Entity) -> Option<Entity> {
        let mut current = selected;
        let mut retained = None;
        let mut visited = Vec::new();
        for _ in 0..32 {
            if visited.contains(&current) {
                break;
            }
            visited.push(current);
            let Ok((_, transition, _)) = self.transitions.get(current) else {
                break;
            };
            retained = Some(transition.outgoing);
            current = transition.outgoing;
        }
        retained
    }

    fn retaining(&self, candidate: Entity) -> Option<(Entity, Transition)> {
        for (incoming, transition, active) in &self.transitions {
            if !active || incoming == candidate {
                continue;
            }
            let mut current = incoming;
            let mut visited = Vec::new();
            for _ in 0..32 {
                if visited.contains(&current) {
                    break;
                }
                visited.push(current);
                let Ok((_, step, _)) = self.transitions.get(current) else {
                    break;
                };
                if step.outgoing == candidate {
                    return Some((incoming, transition.clone()));
                }
                current = step.outgoing;
            }
        }
        None
    }

    fn next(&self, tab: Entity, siblings: &[Entity], closing: &HashSet<Entity>) -> Option<Entity> {
        let mut eligible = Vec::new();
        for sibling in siblings {
            if *sibling == tab || !closing.contains(sibling) && !self.retiring.contains(*sibling) {
                eligible.push(*sibling);
            }
        }
        if eligible.len() <= 1 {
            return None;
        }
        let index = eligible.iter().position(|entity| *entity == tab)?;
        let next = if index + 1 < eligible.len() {
            eligible[index + 1]
        } else {
            eligible[index - 1]
        };
        (next != tab).then_some(next)
    }

    fn preferred(&self, tab: Entity, siblings: &[Entity], closing: &HashSet<Entity>) -> Entity {
        self.active_tab
            .get()
            .filter(|active| siblings.contains(active) && closing.contains(active))
            .unwrap_or(tab)
    }

    fn has_surface(&self, entity: Entity) -> bool {
        if self.surfaces.contains(entity) {
            return true;
        }
        self.archive
            .children_q
            .get(entity)
            .is_ok_and(|children| children.iter().any(|child| self.has_surface(child)))
    }
}

fn admit_closes(mut reader: PopulatedMessageReader<CloseTabRequest>, mut layout: TabCloseLayout) {
    let mut seen = HashSet::new();
    let requests: Vec<Entity> = reader
        .read()
        .filter_map(|request| seen.insert(request.tab).then_some(request.tab))
        .filter(|tab| layout.tabs.contains(*tab) && !layout.retiring.contains(*tab))
        .collect();
    let closing: HashSet<Entity> = requests.iter().copied().collect();
    let mut replacement_spaces = HashSet::new();
    for requested_tab in requests {
        let request = CloseTabRequest { tab: requested_tab };
        let Ok(_) = layout.tabs.get(request.tab) else {
            continue;
        };
        if let Some((incoming, transition)) = layout.retaining(request.tab) {
            let transition = Transition::from((transition, request.tab));
            layout.commands.spawn((
                vmux_ecs::OperationBundle::named("archive.capture-tab"),
                vmux_ecs::OperationRetained,
                TabCaptureIntent { tab: request.tab },
            ));
            layout.commands.trigger(TabClosed);
            layout
                .commands
                .entity(request.tab)
                .insert(PendingTabClose { retire: true });
            layout.commands.entity(incoming).insert(transition);
            continue;
        }
        let siblings = layout.hierarchy.siblings(request.tab);
        let surviving_siblings: Vec<Entity> = siblings
            .iter()
            .copied()
            .filter(|sibling| !closing.contains(sibling) && !layout.retiring.contains(*sibling))
            .collect();
        let active = layout.active_tab.get() == Some(request.tab);
        let mut deferred = false;
        if surviving_siblings.is_empty() {
            let Ok(tab_space) = layout
                .archive
                .child_of
                .get(request.tab)
                .map(|parent| parent.parent())
            else {
                continue;
            };
            let preferred_source = layout.preferred(request.tab, &siblings, &closing);
            if request.tab == preferred_source && !replacement_spaces.contains(&tab_space) {
                let Some(window) = layout
                    .archive
                    .window_hierarchy
                    .get(request.tab)
                    .or_else(|| layout.primary_window.single().ok())
                else {
                    continue;
                };
                deferred = layout.has_surface(request.tab);
                layout.layout_requests.write(TabLayoutSpawnRequest {
                    space: tab_space,
                    primary_window: window,
                    name: Some("Tab 1".to_string()),
                    startup_dir: None,
                    content: TabLayoutSpawnContent::default(),
                    clear_pending_stack: true,
                    focus: true,
                    retire_tab: deferred.then_some(request.tab),
                });
                replacement_spaces.insert(tab_space);
            }
        } else if active && let Some(next) = layout.next(request.tab, &siblings, &closing) {
            deferred = layout.has_surface(request.tab);
            if deferred {
                let pending = layout.transitions.get(request.tab).ok().map(|(_, t, _)| t);
                let visible = layout.retained(request.tab).unwrap_or(request.tab);
                layout.commands.entity(next).insert((
                    LastActivatedAt::now(),
                    Transition::from((visible, request.tab, pending)),
                ));
            } else {
                layout.commands.entity(next).insert(LastActivatedAt::now());
            }
        }

        layout.commands.spawn((
            vmux_ecs::OperationBundle::named("archive.capture-tab"),
            vmux_ecs::OperationRetained,
            TabCaptureIntent { tab: request.tab },
        ));
        layout.commands.trigger(TabClosed);
        layout
            .commands
            .entity(request.tab)
            .insert(PendingTabClose { retire: deferred });
    }
}

fn capture(world: &mut World, tabs: &mut QueryState<(Entity, &TabCaptureIntent)>) {
    let pending = tabs
        .iter(world)
        .map(|(operation, intent)| (operation, intent.tab))
        .collect::<Vec<_>>();
    for (operation, tab) in pending {
        TabCapture { tab }.apply(world);
        world.despawn(operation);
        world.flush();
    }
}

fn finish_tabs(pending: Populated<(Entity, &PendingTabClose)>, mut commands: Commands) {
    for (tab, pending) in &pending {
        if pending.retire {
            commands
                .entity(tab)
                .insert(Retiring)
                .remove::<PendingTabClose>();
        } else {
            commands.entity(tab).despawn();
        }
    }
}

struct TabCapture {
    tab: Entity,
}

impl Command for TabCapture {
    type Out = ();

    fn apply(self, world: &mut World) {
        let tab = self.tab;
        let Ok(Some(root)) = (TabRootSpawn { tab }).apply(world) else {
            return;
        };
        let mut state = SystemState::<TabArchiveLayout>::new(world);
        let selected_stack = state
            .get(world)
            .ok()
            .and_then(|layout| layout.focus.resolve(Some(tab)).2);
        let mut pending = vec![(tab, root)];
        let mut selected_page = None;
        let mut active = None;
        while let Some((live_parent, archive_parent)) = pending.pop() {
            if live_parent != tab && world.get::<PaneSplit>(live_parent).is_none() {
                let Ok((next_selected, next_active)) = (TabPagesCapture {
                    root,
                    live: live_parent,
                    archive: archive_parent,
                    selected_stack,
                    selected_page,
                    active,
                })
                .apply(world);
                selected_page = next_selected;
                active = next_active;
                continue;
            }
            let children = world
                .get::<Children>(live_parent)
                .map(|children| {
                    children
                        .iter()
                        .filter(|child| world.get::<Pane>(*child).is_some())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            for (index, live) in children.into_iter().enumerate().rev() {
                let id = world
                    .get::<PaneId>(live)
                    .map(|id| id.0.clone())
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                let weight = world
                    .get::<PaneSize>(live)
                    .map_or(1.0, |size| size.flex_grow);
                let axis = world
                    .get::<PaneSplit>(live)
                    .map(|split| match split.direction {
                        PaneSplitDirection::Row => SplitAxis::Row,
                        PaneSplitDirection::Column => SplitAxis::Column,
                    });
                let archive = world
                    .spawn((
                        topology::Id(id),
                        topology::Weight(weight),
                        Order(index as u32),
                        ChildOf(archive_parent),
                    ))
                    .id();
                if let Some(axis) = axis {
                    world.entity_mut(archive).insert(topology::Split::new(axis));
                } else {
                    world.entity_mut(archive).insert(topology::Leaf);
                }
                pending.push((live, archive));
            }
        }
        if let Some(page) = selected_page.or_else(|| active.map(|(page, _)| page)) {
            world.entity_mut(page).insert(Active);
        } else {
            world.despawn(root);
        }
        world.flush();
    }
}

struct TabRootSpawn {
    tab: Entity,
}

impl Command for TabRootSpawn {
    type Out = Result<Option<Entity>, Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let tab = self.tab;
        let Some(metadata) = world.get::<Tab>(tab) else {
            return Ok(None);
        };
        let name = metadata.name.clone();
        let directory = metadata.startup_dir.clone();
        let Some(space) = world.get::<ChildOf>(tab).map(ChildOf::parent) else {
            return Ok(None);
        };
        let Some(space_id) = world.get::<SpaceId>(space).map(|id| id.0.clone()) else {
            return Ok(None);
        };
        let Some(children) = world.get::<Children>(space) else {
            return Ok(None);
        };
        let index = children
            .iter()
            .filter(|child| world.get::<Tab>(*child).is_some())
            .position(|child| child == tab);
        Ok(Some(
            world
                .spawn((
                    topology::Root,
                    topology::TabGroup,
                    topology::Materialized,
                    topology::Id(uuid::Uuid::new_v4().to_string()),
                    Name::new(name),
                    topology::TabDirectory(directory),
                    CreatedAt(UnixMillis::now().0),
                    topology::Origin {
                        space_id,
                        tab_index: index,
                    },
                ))
                .id(),
        ))
    }
}

struct TabPagesCapture {
    root: Entity,
    live: Entity,
    archive: Entity,
    selected_stack: Option<Entity>,
    selected_page: Option<Entity>,
    active: Option<(Entity, i64)>,
}

impl Command for TabPagesCapture {
    type Out = Result<(Option<Entity>, Option<(Entity, i64)>), Infallible>;

    fn apply(mut self, world: &mut World) -> Self::Out {
        let mut state = SystemState::<TabArchiveLayout>::new(world);
        let stacks = world
            .get::<Children>(self.live)
            .map(|children| {
                children
                    .iter()
                    .filter(|stack| {
                        world.get::<Stack>(*stack).is_some()
                            && world.get::<Retiring>(*stack).is_none()
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        for (index, stack) in stacks.into_iter().enumerate() {
            let Ok(layout) = state.get(world) else {
                continue;
            };
            let Some(request) = layout.request_page(stack, true) else {
                continue;
            };
            let Some(closed_at) = world.get::<CreatedAt>(self.root).map(|created| created.0) else {
                continue;
            };
            let metadata = ArchivedPage {
                url: request.url,
                title: request.title,
                space_id: request.space_id,
                closed_at,
                launch: request.launch,
                tab_index: request.tab_index,
            };
            let activated = world.get::<LastActivatedAt>(stack).map_or(0, |time| time.0);
            let page = world
                .spawn((
                    metadata,
                    topology::Materialized,
                    Order(index as u32),
                    ChildOf(self.archive),
                ))
                .id();
            if self.selected_stack == Some(stack) {
                self.selected_page = Some(page);
            }
            if self.active.is_none_or(|(_, time)| activated >= time) {
                self.active = Some((page, activated));
            }
            if let Some(workspace) = request.workspace {
                world.entity_mut(page).insert(workspace);
            }
            if let Some(source) = request.source {
                world.trigger(ArchiveCaptureRequest {
                    archive: page,
                    source,
                });
                world.flush();
            }
        }
        Ok((self.selected_page, self.active))
    }
}
