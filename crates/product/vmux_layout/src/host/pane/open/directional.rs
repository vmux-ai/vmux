use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use vmux_api::open_target::{PaneDirection, PaneOpenMode, PaneTarget};
use vmux_ecs::{ActivateRequest, LastActivatedAt, PageOpenRequest, PageOpenTarget};

use crate::host::command::LayoutRequestSet;
use crate::space::FocusedSpace;
use crate::stack::{ActiveTabParam, LayoutFocus, Stack, StackBundle};

use super::super::{
    OpenRequest, Pane, PaneBundle, PaneHierarchy, PaneSplitBundle, PaneSplitDirection,
    PendingCursorWarp, SplitEntrance,
};

pub(in crate::host::pane) struct DirectionalOpenPlugin;

impl Plugin for DirectionalOpenPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<OpenRequest>()
            .add_message::<ResolvedPaneOpen>()
            .add_systems(
                Update,
                (resolve_target, launch_stack)
                    .chain()
                    .in_set(LayoutRequestSet::Handle),
            );
    }
}

#[derive(Message)]
struct ResolvedPaneOpen {
    pane: Entity,
    was_split: bool,
    mode: PaneOpenMode,
    url: String,
}

fn resolve_target(
    mut reader: PopulatedMessageReader<OpenRequest>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    focused_space: FocusedSpace,
    stacks: Query<(), With<Stack>>,
    hierarchy: PaneHierarchy,
    mut commands: Commands,
    mut resolved: MessageWriter<ResolvedPaneOpen>,
) {
    for request in reader.read() {
        let (_, active_pane, _) = focus.resolve(active_tab.get());
        let Some(active) = active_pane else {
            continue;
        };
        let url = request
            .url
            .clone()
            .filter(|url| !url.is_empty())
            .unwrap_or_else(|| focused_space.resolved_startup_url());
        let (pane, was_split) = if request.target == PaneTarget::Existing
            && let Some(sibling) = hierarchy.sibling(active, request.direction)
        {
            (sibling, false)
        } else {
            let split_dir = PaneSplitDirection::from(request.direction);
            let before = matches!(request.direction, PaneDirection::Left | PaneDirection::Top);
            let existing_tabs: Vec<Entity> = hierarchy
                .children(active)
                .map(|children| {
                    children
                        .iter()
                        .filter(|&entity| stacks.contains(entity))
                        .collect()
                })
                .unwrap_or_default();
            let now = LastActivatedAt(vmux_ecs::UnixMillis::now().0).0;
            let existing_bundle = (
                PaneBundle::default(),
                LastActivatedAt(now.saturating_sub(1)),
                ChildOf(active),
            );
            let new_bundle = (
                PaneBundle::default(),
                LastActivatedAt(now),
                SplitEntrance {
                    direction: split_dir,
                    before,
                },
                ChildOf(active),
            );
            let (existing, pane) = if before {
                let new = commands.spawn(new_bundle).id();
                let existing = commands.spawn(existing_bundle).id();
                (existing, new)
            } else {
                let existing = commands.spawn(existing_bundle).id();
                let new = commands.spawn(new_bundle).id();
                (existing, new)
            };
            for tab in existing_tabs {
                commands.entity(tab).insert(ChildOf(existing));
            }
            commands
                .entity(active)
                .insert(PaneSplitBundle::from(split_dir));
            (pane, true)
        };
        resolved.write(ResolvedPaneOpen {
            pane,
            was_split,
            mode: request.mode,
            url,
        });
    }
}

fn launch_stack(
    mut reader: PopulatedMessageReader<ResolvedPaneOpen>,
    focus: LayoutFocus,
    pane_children: Query<&Children, With<Pane>>,
    stacks: Query<Entity, With<Stack>>,
    mut commands: Commands,
    mut page_open_requests: MessageWriter<PageOpenRequest>,
) {
    for open in reader.read() {
        let target_stack = if open.was_split {
            commands
                .spawn((
                    StackBundle::default(),
                    LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                    ChildOf(open.pane),
                ))
                .id()
        } else {
            let stack = match open.mode {
                PaneOpenMode::InPlace => focus.stack(open.pane).or_else(|| {
                    pane_children
                        .get(open.pane)
                        .ok()
                        .and_then(|children| children.iter().find(|&e| stacks.contains(e)))
                }),
                PaneOpenMode::NewStack => None,
            };
            let target = stack.unwrap_or_else(|| {
                commands
                    .spawn((
                        StackBundle::default(),
                        LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                        ChildOf(open.pane),
                    ))
                    .id()
            });
            commands.trigger(ActivateRequest { entity: target });
            target
        };
        page_open_requests.write(PageOpenRequest {
            target: PageOpenTarget::Stack(target_stack),
            url: open.url.clone(),
            request_id: None,
        });
        commands.entity(open.pane).insert(PendingCursorWarp);
    }
}
