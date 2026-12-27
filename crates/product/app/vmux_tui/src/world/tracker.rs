use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_command::{CommandBarOpenRequest, CommandInvocation};
use vmux_layout::pane::{CloseRequest as PaneCloseRequest, Pane};
use vmux_layout::presentation::Retiring;
use vmux_layout::space::FocusedSpace;
use vmux_layout::stack::{
    CloseRequest as StackCloseRequest, CloseStackReason, CloseStackRequest, LayoutFocus, Stack,
};
use vmux_layout::tab::{
    ChooseTreeRequest, CloseRequest as TabCloseRequest, FindWindowRequest, RenameTabPromptRequest,
    Tab,
};

use super::CommandTracker;

#[vmux_ecs::system_set]
pub(super) struct CloseWatchSet;

#[vmux_ecs::system_set]
pub(super) struct CommandTrackSet;

#[vmux_ecs::system_set]
pub(super) struct ModalTrackSet;

pub(super) struct CommandTrackerPlugin;

impl Plugin for CommandTrackerPlugin {
    fn build(&self, app: &mut App) {
        if app
            .world_mut()
            .query::<&CommandTracker>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("CommandTracker"), CommandTracker::default()));
        }
        app.add_message::<TuiQuitRequest>()
            .add_message::<TuiOpenSettingsRequest>()
            .add_systems(
                Update,
                (
                    (
                        watch_stack_closes,
                        watch_pane_tab_closes,
                        watch_last_pane_exit,
                    )
                        .chain()
                        .in_set(CloseWatchSet),
                    track_commands.in_set(CommandTrackSet),
                    (
                        track_choose_tree,
                        track_find_window,
                        track_rename_prompt,
                        track_command_bar,
                    )
                        .chain()
                        .in_set(ModalTrackSet),
                ),
            );
    }
}

type ActiveTabFilter = (With<Tab>, Without<Retiring>);
type ActiveStackFilter = (With<Stack>, Without<Retiring>);

#[vmux_command::command(decode, "quit")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct TuiQuitRequest;

#[vmux_command::command(decode, "open_settings")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct TuiOpenSettingsRequest;

fn watch_stack_closes(
    mut stack_closes: MessageReader<StackCloseRequest>,
    mut direct_stack_closes: MessageReader<CloseStackRequest>,
    mut trackers: Query<&mut CommandTracker>,
) {
    let Ok(mut tracker) = trackers.single_mut() else {
        return;
    };
    let has_stack_close = stack_closes.read().count() > 0;
    let has_direct_stack_close = direct_stack_closes
        .read()
        .any(|request| request.reason == CloseStackReason::ByUser);
    if has_stack_close || has_direct_stack_close {
        tracker.close_requested = true;
    }
}

fn watch_pane_tab_closes(
    mut pane_closes: MessageReader<PaneCloseRequest>,
    mut tab_closes: MessageReader<TabCloseRequest>,
    mut trackers: Query<&mut CommandTracker>,
) {
    let Ok(mut tracker) = trackers.single_mut() else {
        return;
    };
    let has_pane_close = pane_closes.read().count() > 0;
    let has_tab_close = tab_closes.read().count() > 0;
    if has_pane_close || has_tab_close {
        tracker.close_requested = true;
    }
}

fn watch_last_pane_exit(
    focused_space: FocusedSpace,
    tabs: Query<(Entity, &ChildOf), ActiveTabFilter>,
    focus: LayoutFocus,
    pane_children: Query<&Children, With<Pane>>,
    stacks: Query<(), ActiveStackFilter>,
    mut trackers: Query<&mut CommandTracker>,
) {
    let Ok(mut tracker) = trackers.single_mut() else {
        return;
    };
    let close_requested = std::mem::take(&mut tracker.close_requested);
    let space = focused_space.entity();
    let mut active_pages = 0usize;
    for (tab, parent) in &tabs {
        if space.is_some_and(|space| parent.parent() != space) {
            continue;
        }
        for leaf in focus.leaves(tab) {
            if let Ok(children) = pane_children.get(leaf) {
                active_pages += children
                    .iter()
                    .filter(|&child| stacks.contains(child))
                    .count();
            }
        }
    }
    if close_requested && active_pages == 1 && tracker.prev_pages == 1 {
        tracker.exit_requested = true;
    }
    tracker.prev_pages = active_pages;
}

fn track_commands(
    mut invocations: MessageReader<CommandInvocation>,
    mut trackers: Query<&mut CommandTracker>,
) {
    let Ok(mut tracker) = trackers.single_mut() else {
        return;
    };
    for invocation in invocations.read() {
        tracker.dispatched = true;
        if TuiQuitRequest::try_from(invocation).is_ok() {
            tracker.exit_requested = true;
        } else if TuiOpenSettingsRequest::try_from(invocation).is_ok() {
            tracker.settings_requested = true;
        }
    }
}

fn track_choose_tree(
    mut choose_tree: MessageReader<ChooseTreeRequest>,
    mut trackers: Query<&mut CommandTracker>,
) {
    let Ok(mut tracker) = trackers.single_mut() else {
        return;
    };
    if choose_tree.read().count() > 0 {
        tracker.choose_tree_requested = true;
    }
}

fn track_find_window(
    mut find_window: MessageReader<FindWindowRequest>,
    mut trackers: Query<&mut CommandTracker>,
) {
    let Ok(mut tracker) = trackers.single_mut() else {
        return;
    };
    for req in find_window.read() {
        tracker.find_window_requested = true;
        tracker.find_window_query = req.query.clone();
    }
}

fn track_rename_prompt(
    mut rename_prompts: MessageReader<RenameTabPromptRequest>,
    mut trackers: Query<&mut CommandTracker>,
) {
    let Ok(mut tracker) = trackers.single_mut() else {
        return;
    };
    for prompt in rename_prompts.read() {
        tracker.rename_tab_requested = Some((prompt.tab, prompt.current_name.clone()));
    }
}

fn track_command_bar(
    mut requests: MessageReader<CommandBarOpenRequest>,
    mut trackers: Query<&mut CommandTracker>,
) {
    let Ok(mut tracker) = trackers.single_mut() else {
        return;
    };
    for _ in requests.read() {
        if !tracker.choose_tree_requested
            && !tracker.find_window_requested
            && tracker.rename_tab_requested.is_none()
        {
            tracker.space_picker_requested = true;
        }
    }
}
