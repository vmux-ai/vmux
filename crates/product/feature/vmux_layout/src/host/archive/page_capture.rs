use std::collections::HashSet;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_ecs::{
    Active, ArchivedPage, ArchivedPagePosition, CreatedAt, Order, PageArchiveRequest, UnixMillis,
    WorkspaceKind,
};

use super::TabArchiveLayout;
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
    pub(super) workspace: Option<WorkspaceKind>,
}

impl PageCaptureIntent {
    pub(super) fn new(
        request: &PageArchiveRequest,
        closed_at: i64,
        include_empty: bool,
    ) -> Option<(Self, ArchivedPage, ArchivedPagePosition)> {
        if request.url.is_empty() && !include_empty {
            return None;
        }
        Some((
            Self {
                source: request.source,
                workspace: request.workspace,
            },
            ArchivedPage {
                url: request.url.clone(),
                title: request.title.clone(),
                space_id: request.space_id.clone(),
                closed_at,
                launch: request.launch.clone(),
                tab_index: request.tab_index,
            },
            ArchivedPagePosition {
                leaf_pane_id: request.leaf_pane_id.clone(),
                stack_index: request.stack_index,
                pane_path: request.pane_path.clone(),
            },
        ))
    }
}

#[derive(EntityEvent)]
pub(super) struct CapturePage {
    #[event_target]
    pub(super) operation: Entity,
}

fn stack_close(
    mut reader: MessageReader<CloseStackRequest>,
    layout: TabArchiveLayout,
    mut writer: MessageWriter<PageArchiveRequest>,
) {
    let mut seen = HashSet::new();
    for request in reader.read() {
        if request.reason != CloseStackReason::ByUser || !seen.insert(request.stack) {
            continue;
        }
        if let Some(archive) = layout.request(request.stack) {
            writer.write(archive);
        }
    }
}

fn enqueue(mut reader: MessageReader<PageArchiveRequest>, mut commands: Commands) {
    for request in reader.read() {
        if let Some(bundle) = PageCaptureIntent::new(request, UnixMillis::now().0, false) {
            let operation = commands
                .spawn((
                    vmux_ecs::Operation::bundle("archive.capture-page").unwrap(),
                    vmux_ecs::OperationRetained,
                    bundle,
                ))
                .id();
            commands.trigger(CapturePage { operation });
        }
    }
}

#[derive(SystemParam)]
struct PageCaptureSpawner<'w, 's> {
    commands: Commands<'w, 's>,
}

impl PageCaptureSpawner<'_, '_> {
    fn spawn(
        &mut self,
        intent: &PageCaptureIntent,
        page: &ArchivedPage,
        position: &ArchivedPagePosition,
    ) {
        let root = self
            .commands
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
        let validity = topology::ArchivedPositionValidator(position).validate();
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
                let split = self
                    .commands
                    .spawn((
                        topology::Id(step.split_id.clone()),
                        topology::Split::new(step.axis),
                        Order(order),
                        topology::Weight(weight),
                        ChildOf(parent),
                    ))
                    .id();
                for (index, weight) in step.flex_weights.iter().enumerate() {
                    if index != step.child_index {
                        self.commands.spawn((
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
            parent = self
                .commands
                .spawn((
                    topology::Leaf,
                    topology::Id(id),
                    Order(order),
                    topology::Weight(weight),
                    ChildOf(parent),
                ))
                .id();
        }
        let archive = self
            .commands
            .spawn((
                page.clone(),
                ChildOf(parent),
                Order(position.stack_index as u32),
                Active,
                topology::Materialized,
            ))
            .id();
        if let Err(error) = validity {
            self.commands
                .entity(root)
                .insert(topology::InvalidTopology(error.clone()));
            self.commands
                .entity(archive)
                .insert((topology::InvalidTopology(error), position.clone()));
        }
        if let Some(workspace) = intent.workspace {
            self.commands.entity(archive).insert(workspace);
        }
        if let Some(source) = intent.source {
            self.commands
                .trigger(vmux_ecs::page::ArchiveCaptureRequest { archive, source });
        }
    }
}

fn on_page(
    request: On<CapturePage>,
    intents: Query<(&PageCaptureIntent, &ArchivedPage, &ArchivedPagePosition)>,
    mut spawner: PageCaptureSpawner,
) {
    let Ok((intent, page, position)) = intents.get(request.operation) else {
        return;
    };
    spawner.spawn(intent, page, position);
    spawner.commands.entity(request.operation).despawn();
}
