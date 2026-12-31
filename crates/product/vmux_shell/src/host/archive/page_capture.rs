use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::{Command, SystemState};
use vmux_contract::WorkspaceKind;
use vmux_contract::{ArchivedPage, ArchivedPagePosition, PageArchiveRequest};
use vmux_ecs::page::ArchiveCaptureRequest;
use vmux_ecs::{Active, CreatedAt, Order, UnixMillis};

use super::ResolveArchivePage;
use super::topology;
use crate::host::command::LayoutRequestSet;
use crate::stack::{CloseStackReason, CloseStackRequest, CloseStackSet, StackCommandSet};

pub(super) struct PageCapturePlugin;

impl Plugin for PageCapturePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_page)
            .add_systems(
                Update,
                stack_close
                    .after(StackCommandSet)
                    .before(CloseStackSet)
                    .in_set(LayoutRequestSet::Handle),
            )
            .add_systems(
                Update,
                enqueue
                    .after(stack_close)
                    .in_set(super::CaptureEarlySet)
                    .before(CloseStackSet),
            );
    }
}

#[derive(Component, Clone)]
pub(super) struct PageCaptureIntent {
    source: Option<Entity>,
    workspace: Option<WorkspaceKind>,
    page: ArchivedPage,
    position: ArchivedPagePosition,
}

impl TryFrom<(&PageArchiveRequest, i64)> for PageCaptureIntent {
    type Error = ();

    fn try_from((request, closed_at): (&PageArchiveRequest, i64)) -> Result<Self, Self::Error> {
        if request.url.is_empty() {
            return Err(());
        }
        Ok(Self {
            source: request.source,
            workspace: request.workspace,
            page: ArchivedPage {
                url: request.url.clone(),
                title: request.title.clone(),
                space_id: request.space_id.clone(),
                closed_at,
                launch: request.launch.clone(),
                tab_index: request.tab_index,
            },
            position: ArchivedPagePosition {
                leaf_pane_id: request.leaf_pane_id.clone(),
                stack_index: request.stack_index,
                pane_path: request.pane_path.clone(),
            },
        })
    }
}

#[derive(EntityEvent)]
pub(super) struct CapturePage {
    #[event_target]
    pub(super) operation: Entity,
}

fn stack_close(world: &mut World, state: &mut SystemState<MessageReader<CloseStackRequest>>) {
    let mut seen = HashSet::new();
    let stacks: Vec<Entity> = {
        let Ok(mut reader) = state.get_mut(world) else {
            return;
        };
        reader
            .read()
            .filter(|request| request.reason == CloseStackReason::ByUser)
            .filter_map(|request| seen.insert(request.stack).then_some(request.stack))
            .collect()
    };
    for stack in stacks {
        if let Ok(Some(archive)) = (ResolveArchivePage {
            stack,
            include_empty: false,
        })
        .apply(world)
        {
            world.write_message(archive);
        }
    }
}

fn enqueue(mut reader: PopulatedMessageReader<PageArchiveRequest>, mut commands: Commands) {
    for request in reader.read() {
        if let Ok(intent) = PageCaptureIntent::try_from((request, UnixMillis::now().0)) {
            let operation = commands
                .spawn((
                    vmux_ecs::OperationBundle::named("archive.capture-page"),
                    vmux_ecs::OperationRetained,
                    intent,
                ))
                .id();
            commands.trigger(CapturePage { operation });
        }
    }
}

fn on_page(request: On<CapturePage>, intents: Query<&PageCaptureIntent>, mut commands: Commands) {
    let operation = request.operation;
    let Ok(intent) = intents.get(operation) else {
        return;
    };
    let page = &intent.page;
    let position = &intent.position;
    let root = commands
        .spawn((
            topology::Root,
            topology::Id(uuid::Uuid::new_v4().to_string()),
            Name::new(page.title.clone()),
            CreatedAt(page.closed_at),
            topology::Origin {
                space_id: page.space_id.clone(),
                tab_index: page.tab_index,
            },
            topology::Materialized,
        ))
        .id();
    let mut parent = root;
    let validity = topology::ValidatedArchivedPosition::try_from(position);
    if validity.is_ok() {
        for (depth, step) in position.pane_path.iter().enumerate() {
            let (order, weight) = if depth == 0 {
                (0, 1.0)
            } else {
                let previous = &position.pane_path[depth - 1];
                (
                    previous.child_index as u32,
                    previous.flex_weights[previous.child_index],
                )
            };
            let split = commands
                .spawn((
                    topology::Id(step.split_id.clone()),
                    topology::Split::from(step.axis),
                    Order(order),
                    topology::Weight(weight),
                    ChildOf(parent),
                ))
                .id();
            for (index, weight) in step.flex_weights.iter().enumerate() {
                if index != step.child_index {
                    commands.spawn((
                        topology::Slot,
                        Order(index as u32),
                        topology::Weight(*weight),
                        ChildOf(split),
                    ));
                }
            }
            parent = split;
        }
        let (order, weight) = position.pane_path.last().map_or((0, 1.0), |step| {
            (step.child_index as u32, step.flex_weights[step.child_index])
        });
        let id = if position.leaf_pane_id.is_empty() {
            uuid::Uuid::new_v4().to_string()
        } else {
            position.leaf_pane_id.clone()
        };
        parent = commands
            .spawn((
                topology::Leaf,
                topology::Id(id),
                Order(order),
                topology::Weight(weight),
                ChildOf(parent),
            ))
            .id();
    }
    let archive = commands
        .spawn((
            page.clone(),
            ChildOf(parent),
            Order(position.stack_index as u32),
            Active,
            topology::Materialized,
        ))
        .id();
    if let Err(error) = validity {
        commands
            .entity(root)
            .insert(topology::InvalidTopology(error.clone()));
        commands
            .entity(archive)
            .insert((topology::InvalidTopology(error), position.clone()));
    }
    if let Some(workspace) = intent.workspace {
        commands.entity(archive).insert(workspace);
    }
    if let Some(source) = intent.source {
        commands.trigger(ArchiveCaptureRequest { archive, source });
    }
    commands.entity(operation).despawn();
}
