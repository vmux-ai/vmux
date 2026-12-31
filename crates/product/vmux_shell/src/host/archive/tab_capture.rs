use std::convert::Infallible;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemState;
use vmux_contract::{ArchivedPage, SplitAxis};
use vmux_ecs::page::ArchiveCaptureRequest;
use vmux_ecs::{Active, CreatedAt, LastActivatedAt, Order, UnixMillis};

use super::ResolveArchivePage;
use super::topology;
use crate::pane::{Pane, PaneId, PaneSize, PaneSplit, PaneSplitDirection};
use crate::presentation::Retiring;
use crate::space::SpaceId;
use crate::stack::{LayoutFocus, Stack};
use crate::tab::Tab;

pub(super) struct TabCapture {
    pub(super) tab: Entity,
}

impl Command for TabCapture {
    type Out = ();

    fn apply(self, world: &mut World) {
        let tab = self.tab;
        let Ok(Some(root)) = (TabRootSpawn { tab }).apply(world) else {
            return;
        };
        let mut state = SystemState::<LayoutFocus>::new(world);
        let selected_stack = state
            .get(world)
            .ok()
            .and_then(|focus| focus.resolve(Some(tab)).2);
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
                    world
                        .entity_mut(archive)
                        .insert(topology::Split::from(axis));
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
            let Ok(Some(request)) = (ResolveArchivePage {
                stack,
                include_empty: true,
            })
            .apply(world) else {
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
