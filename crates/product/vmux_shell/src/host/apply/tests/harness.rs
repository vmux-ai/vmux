use super::super::*;
use crate::protocol::{Focus, LayoutNode, SplitDirection, Stack as StackDto, Tab as TabDto};
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{ChildOf, Children, Commands, Component, Entity, On, Query};
use vmux_api::layout::NodeId;
use vmux_cef::prelude::HostWindow;

use crate::pane::PaneBundle;
use crate::protocol as proto;
use crate::stack::StackBundle;
use crate::tab::Tab as LayoutTab;

use bevy_ecs::message::Messages;
use vmux_ecs::page::ArchiveCaptureRequest;

pub(super) struct ApplyHarness {
    pub(super) app: App,
    pub(super) space: Entity,
    pub(super) tab: Entity,
    pub(super) pane: Entity,
    pub(super) stack: Entity,
}

impl ApplyHarness {
    pub(super) fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
        Self::install(&mut app);
        let space = app
            .world_mut()
            .spawn((crate::space::Space, vmux_ecs::Active))
            .id();
        let tab = app
            .world_mut()
            .spawn((
                LayoutTab {
                    name: "Work".into(),
                    startup_dir: None,
                },
                ChildOf(space),
            ))
            .id();
        let pane = app
            .world_mut()
            .spawn((PaneBundle::default(), ChildOf(tab)))
            .id();
        let stack = app
            .world_mut()
            .spawn((StackBundle::default(), ChildOf(pane)))
            .id();
        Self {
            app,
            space,
            tab,
            pane,
            stack,
        }
    }

    pub(super) fn intent(&self) -> LayoutSnapshot {
        LayoutSnapshot {
            space_id: None,
            tabs: vec![proto::Tab {
                id: Some(NodeId(NodeKind::Tab, self.tab.to_bits()).to_string()),
                name: "Work".into(),
                is_active: false,
                root: ApplyHarness::pane(
                    Some(&NodeId(NodeKind::Pane, self.pane.to_bits()).to_string()),
                    vec![StackDto {
                        id: Some(NodeId(NodeKind::Stack, self.stack.to_bits()).to_string()),
                        ..Default::default()
                    }],
                ),
            }],
            focused: Default::default(),
        }
    }

    pub(super) fn submit(&mut self, request_id: [u8; 16], snapshot: LayoutSnapshot) {
        self.app.world_mut().write_message(LayoutApplyRequest {
            request_id,
            snapshot,
        });
    }

    pub(super) fn response(&self, request_id: [u8; 16]) -> Result<LayoutSnapshot, String> {
        let messages = self.app.world().resource::<Messages<LayoutApplyResponse>>();
        messages
            .get_cursor()
            .read(messages)
            .find(|response| response.request_id == request_id)
            .expect("correlated layout result")
            .result
            .clone()
    }

    pub(super) fn pane(id: Option<&str>, stacks: Vec<StackDto>) -> LayoutNode {
        LayoutNode::Pane {
            id: id.map(str::to_string),
            is_zoomed: false,
            stacks,
        }
    }

    pub(super) fn split(
        id: Option<&str>,
        children: Vec<LayoutNode>,
        weights: Vec<f32>,
    ) -> LayoutNode {
        LayoutNode::Split {
            id: id.map(str::to_string),
            direction: SplitDirection::Row,
            flex_weights: weights,
            children,
        }
    }

    pub(super) fn snapshot(root: LayoutNode, focus: Focus) -> LayoutSnapshot {
        LayoutSnapshot {
            space_id: None,
            tabs: vec![TabDto {
                id: Some("tab:1".into()),
                name: "S".into(),
                is_active: true,
                root,
            }],
            focused: focus,
        }
    }

    pub(super) fn install(app: &mut App) {
        app.add_message::<LayoutApplyRequest>()
            .add_message::<LayoutApplyResponse>()
            .add_message::<LayoutSnapshotRequest>()
            .add_message::<LayoutSnapshotResponse>()
            .add_message::<crate::TerminalLayoutSpawnRequest>()
            .add_message::<PageOpenRequest>()
            .add_plugins(vmux_ecs::PrimitivesPlugin)
            .add_plugins((LayoutApplyPlugin, crate::archive::ArchivePlugin));
        app.world_mut()
            .spawn(crate::active_pane::LocalActiveStackBundle::from(
                crate::active_pane::ActiveStack::default(),
            ));
    }

    pub(super) fn apply(app: &mut App, snapshot: LayoutSnapshot) -> Result<LayoutSnapshot, String> {
        if !app
            .world()
            .contains_resource::<Messages<LayoutApplyCancelRequest>>()
        {
            Self::install(app);
        }
        let request_id = [42; 16];
        app.world_mut()
            .resource_mut::<Messages<LayoutApplyRequest>>()
            .write(LayoutApplyRequest {
                request_id,
                snapshot,
            });
        app.update();
        let responses = app.world().resource::<Messages<LayoutApplyResponse>>();
        let mut cursor = responses.get_cursor();
        cursor
            .read(responses)
            .find(|response| response.request_id == request_id)
            .expect("layout apply response")
            .result
            .clone()
    }
}

#[derive(Component)]
pub(super) struct UnsavedText(pub(super) String);

fn transfer_text(
    request: On<ArchiveCaptureRequest>,
    children: Query<&Children>,
    buffers: Query<&UnsavedText>,
    archives: Query<&vmux_contract::ArchivedPage>,
    mut commands: Commands,
) {
    let Ok(archive) = archives.get(request.archive) else {
        return;
    };
    if !archive.url.starts_with("file:") {
        return;
    }
    if let Ok(children) = children.get(request.source) {
        for child in children.iter() {
            if buffers.get(child).is_ok() {
                commands.entity(child).insert(ChildOf(request.archive));
            }
        }
    }
}

#[derive(Component)]
pub(super) struct ReparentAfterAccept(pub(super) Entity);

#[derive(Component)]
pub(super) struct RebindWindowAfterAccept(pub(super) Entity);

pub(super) struct ReconciliationFixturePlugin;

impl Plugin for ReconciliationFixturePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(transfer_text).add_systems(
            Update,
            (reparent_after_accept, rebind_window_after_accept)
                .after(Accept)
                .before(Commit),
        );
    }
}

fn reparent_after_accept(
    changes: Query<(Entity, &ReparentAfterAccept)>,
    operations: Query<&Reconcile, Without<Completed>>,
    mut commands: Commands,
) {
    if operations.is_empty() {
        return;
    }
    for (entity, change) in &changes {
        commands.entity(entity).insert(ChildOf(change.0));
    }
}

fn rebind_window_after_accept(
    mut changes: Query<(&RebindWindowAfterAccept, &mut HostWindow)>,
    operations: Query<&Reconcile, Without<Completed>>,
) {
    if operations.is_empty() {
        return;
    }
    for (change, mut host) in &mut changes {
        host.0 = change.0;
    }
}
