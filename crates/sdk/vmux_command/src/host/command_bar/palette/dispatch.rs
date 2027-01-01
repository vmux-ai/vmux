use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::path::Path;
use vmux_api::VmuxRoute;
use vmux_api::command_bar::{
    CommandBarPick, CommandPaletteActivateRequest, CommandPaletteSubmitRequest,
    CommandPaletteSurface, ExRequest, InvokeRequest, OpenRequest, PaletteMode, PickRequest,
    PromptRequest, SwitchTabRequest,
};
use vmux_api::open_target::OpenTarget;
use vmux_api::prompt_media::{ChatAttachPaths, ChatSubmitAttachment};
use vmux_manifest::{CommandBarContribution, ContributionActivated};

use super::rows::{
    PaletteQuery, PaletteRow, PaletteRowKind, PaletteRowsSnapshot, PromptTargetMatchesFn,
    QueryOpensTypedUrlFn,
};
use super::{
    DraftQueryReplaced, PaletteContributionRows, PaletteDraftInput, PaletteOpen, PaletteSnapshot,
};
use crate::host::command_bar::CommandBarDismiss;

pub(super) struct PaletteDispatchPlugin;

impl Plugin for PaletteDispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(vmux_ecs::UiIpcEventPlugin::<(
            CommandPaletteSubmitRequest,
            CommandPaletteActivateRequest,
        )>::default())
            .add_observer(submit_input)
            .add_observer(submit_attachment_prompt)
            .add_observer(activate)
            .add_observer(submit_fallback)
            .add_observer(apply_row);
    }
}

#[derive(EntityEvent)]
struct SubmitAttachmentPrompt {
    #[event_target]
    target: Entity,
}

fn submit_attachment_prompt(
    trigger: On<SubmitAttachmentPrompt>,
    mut palettes: Query<(
        &PaletteOpen,
        &mut PaletteDraftInput,
        &PaletteSnapshot,
        &PaletteRowsSnapshot,
    )>,
    mut commands: Commands,
) {
    let target = trigger.event().target;
    let Ok((opened, mut input, snapshot, rows)) = palettes.get_mut(target) else {
        return;
    };
    let default_target_url = rows
        .default_target
        .as_ref()
        .and_then(Option::<&str>::from)
        .unwrap_or_default();
    if opened.0.prompt_context.offline_only && default_target_url.is_empty() {
        return;
    }
    if !default_target_url.is_empty() {
        input.close_revision = input.close_revision.wrapping_add(1).max(1);
        commands.trigger(CommandBarDismiss {
            webview: target,
            restore_keyboard: true,
        });
    }
    commands.trigger(vmux_ecs::UiEvent {
        page: target,
        payload: PromptRequest {
            text: String::new(),
            target_url: (!default_target_url.is_empty()).then(|| default_target_url.to_string()),
            attachments: snapshot
                .attachments
                .iter()
                .map(ChatSubmitAttachment::from)
                .collect(),
        },
    });
}

#[derive(EntityEvent)]
struct DispatchPaletteRow {
    #[event_target]
    target: Entity,
    row: PaletteRow,
    open_target: Option<OpenTarget>,
}

#[derive(EntityEvent)]
struct SubmitPaletteFallback {
    #[event_target]
    target: Entity,
    beats_guessed_url: bool,
}

fn submit_fallback(
    trigger: On<SubmitPaletteFallback>,
    mut palettes: Query<(
        &PaletteOpen,
        &mut PaletteDraftInput,
        &PaletteSnapshot,
        &PaletteRowsSnapshot,
    )>,
    mut commands: Commands,
) {
    let (target, beats_guessed_url) = (trigger.event().target, trigger.event().beats_guessed_url);
    let Ok((opened, mut input, snapshot, rows)) = palettes.get_mut(target) else {
        return;
    };
    let dismiss = CommandBarDismiss {
        webview: target,
        restore_keyboard: true,
    };
    if input.surface == CommandPaletteSurface::Start {
        if rows.mode == PaletteMode::Slash && rows.items.is_empty() || rows.numbered {
            return;
        }
        if rows.start_prompt_mode {
            let default_target_url = rows
                .default_target
                .as_ref()
                .and_then(Option::<&str>::from)
                .unwrap_or_default();
            if opened.0.prompt_context.offline_only && default_target_url.is_empty() {
                return;
            }
            input.close_revision = input.close_revision.wrapping_add(1).max(1);
            commands.trigger(dismiss);
            commands.trigger(vmux_ecs::UiEvent {
                page: target,
                payload: PromptRequest {
                    text: input.query.trim().to_string(),
                    target_url: (!default_target_url.is_empty())
                        .then(|| default_target_url.to_string()),
                    attachments: snapshot
                        .attachments
                        .iter()
                        .map(ChatSubmitAttachment::from)
                        .collect(),
                },
            });
            return;
        }
    }
    if let PaletteMode::Picking(picker) = &rows.mode {
        if opened.0.picker_typed {
            input.close_revision = input.close_revision.wrapping_add(1).max(1);
            commands.trigger(dismiss);
            commands.trigger(vmux_ecs::UiEvent {
                page: target,
                payload: PickRequest {
                    pick: CommandBarPick::Typed {
                        picker: picker.clone(),
                        value: input.query.trim().to_string(),
                    },
                },
            });
        }
        return;
    }
    if matches!(rows.mode, PaletteMode::Ex) {
        if let Some(line) = input
            .query
            .strip_prefix(':')
            .map(str::trim)
            .filter(|body| !body.is_empty())
            .map(str::to_string)
        {
            input.close_revision = input.close_revision.wrapping_add(1).max(1);
            commands.trigger(dismiss);
            commands.trigger(vmux_ecs::UiEvent {
                page: target,
                payload: ExRequest { line },
            });
        }
        return;
    }
    let closes = !beats_guessed_url
        && QueryOpensTypedUrlFn::from(PaletteQuery(&input.query))(
            opened.0.target,
            input.navigating,
        );
    if !closes && (input.query.trim_start().starts_with('@') || input.query.is_empty()) {
        return;
    }
    if closes {
        input.close_revision = input.close_revision.wrapping_add(1).max(1);
        commands.trigger(dismiss);
    }
    commands.trigger(vmux_ecs::UiEvent {
        page: target,
        payload: OpenRequest {
            value: input.query.clone(),
            open: opened.0.target,
        },
    });
}

fn apply_row(trigger: On<DispatchPaletteRow>, mut commands: Commands) {
    let event = trigger.event();
    let target = event.target;
    let row = &event.row;
    let open_target = event.open_target;
    match row.kind {
        PaletteRowKind::File => {
            let value = String::from(vmux_path::FileUrlLocation(
                Path::new(&row.display.file_path),
                None,
                None,
                None,
            ));
            commands.trigger(vmux_ecs::UiEvent {
                page: target,
                payload: OpenRequest {
                    value,
                    open: open_target,
                },
            });
        }
        PaletteRowKind::Stack => {
            if let Some((pane, index)) = row.tab {
                commands.trigger(vmux_ecs::UiEvent {
                    page: target,
                    payload: SwitchTabRequest { pane, index },
                });
            }
        }
        PaletteRowKind::Command => {
            commands.trigger(vmux_ecs::UiEvent {
                page: target,
                payload: InvokeRequest {
                    id: row.command_id.clone(),
                    open: open_target,
                },
            });
        }
        PaletteRowKind::Pick => {
            if let Some(pick) = row.pick.clone() {
                commands.trigger(vmux_ecs::UiEvent {
                    page: target,
                    payload: PickRequest { pick },
                });
            }
        }
        PaletteRowKind::Page
        | PaletteRowKind::Navigate
        | PaletteRowKind::History
        | PaletteRowKind::Search => {
            if !row.display.url.is_empty() {
                commands.trigger(vmux_ecs::UiEvent {
                    page: target,
                    payload: OpenRequest {
                        value: row.display.url.clone(),
                        open: open_target,
                    },
                });
            }
        }
        PaletteRowKind::Slash | PaletteRowKind::Disabled => {}
    }
}

fn submit_input(
    trigger: On<vmux_ecs::UiEvent<CommandPaletteSubmitRequest>>,
    palettes: Query<(
        &PaletteOpen,
        &PaletteDraftInput,
        &PaletteSnapshot,
        &PaletteRowsSnapshot,
        &PaletteContributionRows,
    )>,
    contributions: Query<&CommandBarContribution>,
    mut commands: Commands,
) {
    let target = trigger.event().page;
    let Ok((opened, input, snapshot, rows, contributed)) = palettes.get(target) else {
        return;
    };
    let open_id = trigger.event().payload.open_id;
    if open_id != opened.0.open_id {
        return;
    }
    let selected = snapshot.projection.selected as usize;
    if let Some(entity) = selected
        .checked_sub(rows.items.len())
        .and_then(|index| contributed.entities.get(index).copied())
        && let Ok(contribution) = contributions.get(entity)
    {
        commands.trigger(ContributionActivated {
            target: entity,
            webview: target,
            query: input.query.clone(),
            open: opened.0.target,
        });
        if contribution.close {
            commands.trigger(CommandBarDismiss {
                webview: target,
                restore_keyboard: true,
            });
        }
        return;
    }
    let clamped = selected.min(rows.items.len().saturating_sub(1));
    let trimmed = input.query.trim();
    if input.surface == CommandPaletteSurface::Start
        && trimmed.is_empty()
        && !snapshot.attachments.is_empty()
    {
        commands.trigger(SubmitAttachmentPrompt { target });
        return;
    }
    let beats_guessed_url = rows.items.get(clamped).is_some_and(|row| match row.kind {
        PaletteRowKind::Page => {
            VmuxRoute::try_from(trimmed).is_ok() && row.display.url.starts_with(trimmed)
        }
        PaletteRowKind::File => {
            !row.display.directory
                && !trimmed.contains("://")
                && row
                    .display
                    .file_path
                    .rsplit('/')
                    .next()
                    .unwrap_or(&row.display.file_path)
                    .eq_ignore_ascii_case(trimmed)
        }
        _ => false,
    });
    let activate_selected = rows.items.get(clamped).is_some_and(|selected_row| {
        if input.surface == CommandPaletteSurface::Start {
            if (rows.mode == PaletteMode::Slash && rows.items.is_empty()) || trimmed.is_empty() {
                return false;
            }
            if rows.numbered {
                return true;
            }
            if rows.start_prompt_mode {
                return input.navigating || PromptTargetMatchesFn::from(selected_row)(&input.query);
            }
        } else if matches!(rows.mode, PaletteMode::Picking(_)) {
            return !opened.0.picker_typed;
        } else if matches!(rows.mode, PaletteMode::Ex) {
            return input.navigating;
        }
        beats_guessed_url
            || !QueryOpensTypedUrlFn::from(PaletteQuery(&input.query))(
                opened.0.target,
                input.navigating,
            )
    });
    if activate_selected {
        commands.trigger(vmux_ecs::UiEvent {
            page: target,
            payload: CommandPaletteActivateRequest {
                open_id,
                index: clamped as u32,
            },
        });
        return;
    }
    commands.trigger(SubmitPaletteFallback {
        target,
        beats_guessed_url,
    });
}

fn activate(
    trigger: On<vmux_ecs::UiEvent<CommandPaletteActivateRequest>>,
    mut palettes: Query<(
        &PaletteOpen,
        &mut PaletteDraftInput,
        &PaletteSnapshot,
        &PaletteRowsSnapshot,
        &PaletteContributionRows,
    )>,
    contributions: Query<&CommandBarContribution>,
    mut commands: Commands,
) {
    let target = trigger.event().page;
    let Ok((opened, mut input, snapshot, rows, contributed)) = palettes.get_mut(target) else {
        return;
    };
    if trigger.event().payload.open_id != opened.0.open_id {
        return;
    }
    let index = trigger.event().payload.index as usize;
    if let Some(entity) = index
        .checked_sub(rows.items.len())
        .and_then(|offset| contributed.entities.get(offset).copied())
        && let Ok(contribution) = contributions.get(entity)
    {
        commands.trigger(ContributionActivated {
            target: entity,
            webview: target,
            query: input.query.clone(),
            open: opened.0.target,
        });
        if contribution.close {
            commands.trigger(CommandBarDismiss {
                webview: target,
                restore_keyboard: true,
            });
        }
        return;
    }
    let Some(row) = rows.items.get(index) else {
        return;
    };
    let attachments = &snapshot.attachments;
    if input.surface == CommandPaletteSurface::Start
        && input.query.trim_start().starts_with('@')
        && row.kind == PaletteRowKind::File
    {
        if row.display.directory {
            let next = format!("@{}", row.display.file_path);
            let _ = DraftQueryReplaced::from((&mut *input, next.as_str()));
        } else {
            let path = row.display.file_path.clone();
            let _ = DraftQueryReplaced::from((&mut *input, ""));
            commands.trigger(vmux_ecs::UiEvent {
                page: target,
                payload: ChatAttachPaths { paths: vec![path] },
            });
        }
        return;
    }
    if (bool::from(PaletteQuery(&input.query)) || !attachments.is_empty())
        && let Some(target_url) = Option::<&str>::from(row)
    {
        if opened.0.prompt_context.offline_only && !row.page_is_local {
            return;
        }
        input.close_revision = input.close_revision.wrapping_add(1).max(1);
        commands.trigger(CommandBarDismiss {
            webview: target,
            restore_keyboard: true,
        });
        if PromptTargetMatchesFn::from(row)(&input.query) && attachments.is_empty() {
            commands.trigger(vmux_ecs::UiEvent {
                page: target,
                payload: OpenRequest {
                    value: target_url.to_string(),
                    open: opened.0.target,
                },
            });
        } else {
            commands.trigger(vmux_ecs::UiEvent {
                page: target,
                payload: PromptRequest {
                    text: input.query.trim().to_string(),
                    target_url: (!target_url.is_empty()).then(|| target_url.to_string()),
                    attachments: attachments.iter().map(ChatSubmitAttachment::from).collect(),
                },
            });
        }
        return;
    }
    if row.kind == PaletteRowKind::Slash {
        let next = format!("/{} ", row.slash_name);
        let _ = DraftQueryReplaced::from((&mut *input, next.as_str()));
        return;
    }
    input.close_revision = input.close_revision.wrapping_add(1).max(1);
    commands.trigger(CommandBarDismiss {
        webview: target,
        restore_keyboard: true,
    });
    commands.trigger(DispatchPaletteRow {
        target,
        row: row.clone(),
        open_target: opened.0.target,
    });
}
