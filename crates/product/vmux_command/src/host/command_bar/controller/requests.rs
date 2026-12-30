use std::sync::atomic::{AtomicU64, Ordering};

use bevy_app::prelude::*;
use bevy_ecs::message::MessageReader;
use bevy_ecs::prelude::*;
use vmux_api::command_bar::{
    CommandBarPickRow, CommandBarPicker, CommandBarTab, CommandBarUiState, OpenId,
};
use vmux_api::open_target::OpenTarget;
use vmux_ecs::UiStateWrite;
use vmux_ui::i18n::Locale;

use super::super::palette::{PaletteQuery, QueryOpensAtEndFn};
use super::ControllerSet;
use crate::host::snapshot::{
    CommandBarContextSnapshot, CommandBarPagesSnapshot, CommandBarProjectRoots,
    CommandBarWorkSnapshot,
};
use crate::{
    CommandBarContribution, CommandBarContributionFilter, CommandBarOpenProjection,
    CommandBarOpenRequest, CommandInvocation, ProjectedCommandBarOpen, ResolvedLocale,
};

pub(super) struct RequestsPlugin;

impl Plugin for RequestsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(project_open).add_systems(
            Update,
            (
                read_toggle_and_edit,
                read_path_and_commands,
                read_open_and_dismiss,
            )
                .chain()
                .in_set(ControllerSet::ReadIntents),
        );
    }
}

#[crate::command("command_bar_open")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CommandBarToggleRequest;

#[crate::command("command_bar_edit_page")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CommandBarEditPageRequest;

#[crate::command("command_bar_open_path")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CommandBarPathRequest;

#[crate::command("command_bar_open_commands")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CommandBarCommandsRequest;

#[crate::command(decode, "stack_close")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DismissOnCloseRequest;

#[crate::command(
    decode,
    "stack_next" => Self,
    "stack_previous" => Self,
    "select_pane_left" => Self,
    "select_pane_right" => Self,
    "select_pane_up" => Self,
    "select_pane_down" => Self,
)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DismissOnNavigateRequest;

#[derive(Message, Clone)]
pub(super) struct CommandBarOpenIntent {
    pub(super) toggle: bool,
    pub(super) dismiss: bool,
    pub(super) dismiss_nav: bool,
    pub(super) from_open: bool,
    pub(super) request: CommandBarOpenRequest,
}

#[derive(EntityEvent)]
pub(super) struct ProjectCommandBarOpen {
    #[event_target]
    pub(super) layout: Entity,
    pub(super) url: String,
    pub(super) tabs: Vec<CommandBarTab>,
    pub(super) replace_active_stack: bool,
    pub(super) picker: Option<CommandBarPicker>,
    pub(super) picks: Vec<CommandBarPickRow>,
    pub(super) picker_label: String,
    pub(super) picker_placeholder: String,
    pub(super) picker_typed: bool,
    pub(super) picker_numbered: bool,
}

fn read_toggle_and_edit(
    mut toggle: MessageReader<CommandBarToggleRequest>,
    mut edit_page: MessageReader<CommandBarEditPageRequest>,
    mut intents: MessageWriter<CommandBarOpenIntent>,
) {
    if toggle.read().count() > 0 {
        intents.write(CommandBarOpenIntent {
            toggle: true,
            dismiss: false,
            dismiss_nav: false,
            from_open: false,
            request: CommandBarOpenRequest {
                query: Some(String::new()),
                ..Default::default()
            },
        });
    }
    if edit_page.read().count() > 0 {
        intents.write(CommandBarOpenIntent {
            toggle: true,
            dismiss: false,
            dismiss_nav: false,
            from_open: false,
            request: CommandBarOpenRequest {
                replace_active_stack: true,
                ..Default::default()
            },
        });
    }
}

fn read_path_and_commands(
    mut path: MessageReader<CommandBarPathRequest>,
    mut commands: MessageReader<CommandBarCommandsRequest>,
    mut intents: MessageWriter<CommandBarOpenIntent>,
) {
    if path.read().count() > 0 {
        intents.write(CommandBarOpenIntent {
            toggle: true,
            dismiss: false,
            dismiss_nav: false,
            from_open: false,
            request: CommandBarOpenRequest {
                query: Some("/".to_string()),
                ..Default::default()
            },
        });
    }
    if commands.read().count() > 0 {
        intents.write(CommandBarOpenIntent {
            toggle: true,
            dismiss: false,
            dismiss_nav: false,
            from_open: false,
            request: CommandBarOpenRequest {
                query: Some(">".to_string()),
                ..Default::default()
            },
        });
    }
}

fn read_open_and_dismiss(
    mut open_requests: MessageReader<CommandBarOpenRequest>,
    mut invocations: MessageReader<CommandInvocation>,
    mut intents: MessageWriter<CommandBarOpenIntent>,
) {
    for open in open_requests.read() {
        intents.write(CommandBarOpenIntent {
            toggle: true,
            dismiss: false,
            dismiss_nav: false,
            from_open: true,
            request: open.clone(),
        });
    }
    for invocation in invocations.read() {
        if DismissOnCloseRequest::try_from(invocation).is_ok() {
            intents.write(CommandBarOpenIntent {
                toggle: false,
                dismiss: true,
                dismiss_nav: false,
                from_open: false,
                request: CommandBarOpenRequest::default(),
            });
        } else if DismissOnNavigateRequest::try_from(invocation).is_ok() {
            intents.write(CommandBarOpenIntent {
                toggle: false,
                dismiss: false,
                dismiss_nav: true,
                from_open: false,
                request: CommandBarOpenRequest::default(),
            });
        }
    }
}

fn project_open(
    trigger: On<ProjectCommandBarOpen>,
    projects: Query<&CommandBarProjectRoots>,
    context: Query<&CommandBarContextSnapshot>,
    pages: Query<&CommandBarPagesSnapshot>,
    work: Query<&CommandBarWorkSnapshot>,
    contributions: Query<CommandBarContribution, CommandBarContributionFilter>,
    locales: Query<&ResolvedLocale>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let locale = locales
        .iter()
        .next()
        .map(|locale| locale.0.clone())
        .unwrap_or_else(Locale::preferred);
    let target = event.replace_active_stack.then_some(OpenTarget::InPlace);
    static NEXT_OPEN_ID: AtomicU64 = AtomicU64::new(1);
    let next_id = NEXT_OPEN_ID.fetch_add(1, Ordering::Relaxed).max(1);
    let mut payload = ProjectedCommandBarOpen::from((
        &contributions,
        CommandBarOpenProjection {
            open_id: OpenId(next_id),
            native_windowed: false,
            context: context.iter().next().cloned().unwrap_or_default(),
            url: event.url.clone(),
            pages: pages.iter().next().cloned().unwrap_or_default(),
            projects: projects.iter().next().cloned().unwrap_or_default(),
            work: work.iter().next().cloned().unwrap_or_default(),
            locale,
            tabs: event.tabs.clone(),
            target,
        },
    ))
    .0;
    payload.picker.clone_from(&event.picker);
    payload.picker_label.clone_from(&event.picker_label);
    payload
        .picker_placeholder
        .clone_from(&event.picker_placeholder);
    payload.picker_typed = event.picker_typed;
    payload.picker_numbered = event.picker_numbered;
    payload.caret_at_end =
        QueryOpensAtEndFn::from(PaletteQuery(&payload.url))(payload.picker.as_ref());
    payload.picks.clone_from(&event.picks);
    commands.trigger(UiStateWrite::<CommandBarUiState>::from_event(
        event.layout,
        &payload,
    ));
}
