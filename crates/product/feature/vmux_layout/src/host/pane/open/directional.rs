use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::{Commands, SystemParam};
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

#[derive(SystemParam)]
struct DirectionalSplit<'w, 's> {
    pane_children: Query<'w, 's, &'static Children, With<Pane>>,
    stacks: Query<'w, 's, Entity, With<Stack>>,
    hierarchy: PaneHierarchy<'w, 's>,
    commands: Commands<'w, 's>,
}

impl DirectionalSplit<'_, '_> {
    fn resolve(
        &mut self,
        active: Entity,
        direction: PaneDirection,
        target: PaneTarget,
    ) -> (Entity, bool) {
        if target == PaneTarget::Existing
            && let Some(sibling) = self.hierarchy.sibling(active, direction)
        {
            return (sibling, false);
        }
        let split_dir = PaneSplitDirection::from(direction);
        let before = matches!(direction, PaneDirection::Left | PaneDirection::Top);
        let existing_tabs: Vec<Entity> = self
            .pane_children
            .get(active)
            .map(|children| {
                children
                    .iter()
                    .filter(|&entity| self.stacks.contains(entity))
                    .collect()
            })
            .unwrap_or_default();
        let now = LastActivatedAt::now().0;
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
            let new = self.commands.spawn(new_bundle).id();
            let existing = self.commands.spawn(existing_bundle).id();
            (existing, new)
        } else {
            let existing = self.commands.spawn(existing_bundle).id();
            let new = self.commands.spawn(new_bundle).id();
            (existing, new)
        };
        for tab in existing_tabs {
            self.commands.entity(tab).insert(ChildOf(existing));
        }
        self.commands
            .entity(active)
            .insert(PaneSplitBundle::from(split_dir));
        (pane, true)
    }
}

fn resolve_target(
    mut reader: PopulatedMessageReader<OpenRequest>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    focused_space: FocusedSpace,
    mut splitter: DirectionalSplit,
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
        let (pane, was_split) = splitter.resolve(active, request.direction, request.target);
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
                    LastActivatedAt::now(),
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
                        LastActivatedAt::now(),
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
