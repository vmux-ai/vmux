use bevy::prelude::*;
use bevy_cef::prelude::{UiEventPlugin, UiInput};
use vmux_api::command_bar::{
    CommandBarPick, CommandPaletteActivateRequest, CommandPaletteSubmitRequest, ExRequest,
    InvokeRequest, OpenRequest, PaletteMode, PickRequest, SwitchTabRequest,
};
use vmux_api::prompt_media::ChatAttachPaths;
use vmux_ecs::launcher::{CommandBarContribution, CommandBarContributionActivated};

use super::rows::{PaletteRow, PaletteRowKind, PaletteRowsSnapshot};
use super::{PaletteContributionRows, PaletteDraftInput, PaletteOpen, PaletteSnapshot};
use crate::host::command_bar::CommandBarDismiss;

pub(super) struct PaletteDispatchPlugin;

impl Plugin for PaletteDispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiEventPlugin::<(
            CommandPaletteSubmitRequest,
            CommandPaletteActivateRequest,
        )>::default())
            .add_observer(submit_input)
            .add_observer(activate);
    }
}

type SubmitPalettes<'w, 's> = Query<
    'w,
    's,
    (
        &'static PaletteOpen,
        &'static mut PaletteDraftInput,
        &'static PaletteSnapshot,
        &'static PaletteRowsSnapshot,
        &'static PaletteContributionRows,
    ),
>;

fn submit_input(
    trigger: On<UiInput<CommandPaletteSubmitRequest>>,
    mut palettes: SubmitPalettes,
    contributions: Query<&CommandBarContribution>,
    mut commands: Commands,
) {
    let target = trigger.event().webview;
    let Ok((opened, mut input, snapshot, rows, contributed)) = palettes.get_mut(target) else {
        return;
    };
    let open_id = trigger.event().payload.open_id;
    if open_id != opened.0.open_id {
        return;
    }
    let selected = snapshot.projection.selected as usize;
    if let Some(entity) = selected
        .checked_sub(rows.items.len())
        .and_then(|index| contributed.0.get(index).copied())
        && let Ok(contribution) = contributions.get(entity)
    {
        commands.trigger(CommandBarContributionActivated {
            target: entity,
            webview: target,
            query: input.query.clone(),
            open: opened.0.target,
        });
        if contribution.close {
            commands.trigger(CommandBarDismiss::new(target, true));
        }
        return;
    }
    let clamped = rows.selected(selected);
    let attachments = &snapshot.attachments;
    if input.surface.is_start() && input.query.trim().is_empty() && !attachments.is_empty() {
        let target_url = rows.default_prompt_target();
        if !target_url.is_empty() {
            input.bump_close_revision();
            commands.trigger(CommandBarDismiss::new(target, true));
        }
        let payload = PaletteDraftInput::prompt_request("", target_url, attachments);
        commands.trigger(UiInput {
            webview: target,
            payload,
        });
        return;
    }
    if rows.should_activate_selected(opened, &input, clamped) {
        let payload = CommandPaletteActivateRequest {
            open_id,
            index: clamped as u32,
        };
        commands.trigger(UiInput {
            webview: target,
            payload,
        });
        return;
    }
    if input.surface.is_start() {
        if rows.mode == PaletteMode::Slash && rows.items.is_empty() || rows.numbered {
            return;
        }
        if rows.start_prompt_mode {
            input.bump_close_revision();
            commands.trigger(CommandBarDismiss::new(target, true));
            let payload = PaletteDraftInput::prompt_request(
                input.query.trim(),
                rows.default_prompt_target(),
                attachments,
            );
            commands.trigger(UiInput {
                webview: target,
                payload,
            });
            return;
        }
    }
    submit_typed_fallback(target, opened, &mut input, rows, clamped, &mut commands);
}

fn submit_typed_fallback(
    target: Entity,
    opened: &PaletteOpen,
    input: &mut PaletteDraftInput,
    rows: &PaletteRowsSnapshot,
    clamped: usize,
    commands: &mut Commands,
) {
    if let PaletteMode::Picking(picker) = &rows.mode {
        if opened.0.picker_typed {
            input.bump_close_revision();
            commands.trigger(CommandBarDismiss::new(target, true));
            let payload = PickRequest {
                pick: CommandBarPick::Typed {
                    picker: picker.clone(),
                    value: input.query.trim().to_string(),
                },
            };
            commands.trigger(UiInput {
                webview: target,
                payload,
            });
        }
        return;
    }
    if matches!(rows.mode, PaletteMode::Ex) {
        if let Some(line) = PaletteOpen::parse_ex_line(&input.query) {
            input.bump_close_revision();
            commands.trigger(CommandBarDismiss::new(target, true));
            commands.trigger(UiInput {
                webview: target,
                payload: ExRequest { line },
            });
        }
        return;
    }
    let closes = !PaletteRowsSnapshot::row_beats_guessed_url(rows.items.get(clamped), &input.query)
        && PaletteDraftInput::opens_typed_url_on_enter(
            &input.query,
            opened.0.target,
            input.navigating,
        );
    if !closes && (PaletteDraftInput::only_files(&input.query) || input.query.is_empty()) {
        return;
    }
    if closes {
        input.bump_close_revision();
        commands.trigger(CommandBarDismiss::new(target, true));
    }
    let payload = OpenRequest {
        value: input.query.clone(),
        open: opened.0.target,
    };
    commands.trigger(UiInput {
        webview: target,
        payload,
    });
}

fn activate(
    trigger: On<UiInput<CommandPaletteActivateRequest>>,
    mut palettes: SubmitPalettes,
    contributions: Query<&CommandBarContribution>,
    mut commands: Commands,
) {
    let target = trigger.event().webview;
    let Ok((opened, mut input, snapshot, rows, contributed)) = palettes.get_mut(target) else {
        return;
    };
    if trigger.event().payload.open_id != opened.0.open_id {
        return;
    }
    let index = trigger.event().payload.index as usize;
    if let Some(entity) = index
        .checked_sub(rows.items.len())
        .and_then(|offset| contributed.0.get(offset).copied())
        && let Ok(contribution) = contributions.get(entity)
    {
        commands.trigger(CommandBarContributionActivated {
            target: entity,
            webview: target,
            query: input.query.clone(),
            open: opened.0.target,
        });
        if contribution.close {
            commands.trigger(CommandBarDismiss::new(target, true));
        }
        return;
    }
    let Some(row) = rows.items.get(index) else {
        return;
    };
    let attachments = &snapshot.attachments;
    if input.surface.is_start()
        && PaletteDraftInput::only_files(&input.query)
        && row.kind == PaletteRowKind::File
    {
        if row.display.directory {
            input.replace_query(&format!("@{}", row.display.file_path));
        } else {
            let path = row.display.file_path.clone();
            input.replace_query("");
            commands.trigger(UiInput {
                webview: target,
                payload: ChatAttachPaths { paths: vec![path] },
            });
        }
        return;
    }
    if (PaletteDraftInput::is_prompt(&input.query) || !attachments.is_empty())
        && let Some(target_url) = PaletteRowsSnapshot::prompt_target_url(row)
    {
        input.bump_close_revision();
        commands.trigger(CommandBarDismiss::new(target, true));
        if PaletteRowsSnapshot::prompt_target_matches(row, &input.query) && attachments.is_empty() {
            commands.trigger(UiInput {
                webview: target,
                payload: OpenRequest {
                    value: target_url.to_string(),
                    open: opened.0.target,
                },
            });
        } else {
            commands.trigger(UiInput {
                webview: target,
                payload: PaletteDraftInput::prompt_request(
                    input.query.trim(),
                    target_url,
                    attachments,
                ),
            });
        }
        return;
    }
    if row.kind == PaletteRowKind::Slash {
        input.replace_query(&format!("/{} ", row.slash_name));
        return;
    }
    input.bump_close_revision();
    commands.trigger(CommandBarDismiss::new(target, true));
    dispatch_row_payload(target, row, opened.0.target, &mut commands);
}

fn dispatch_row_payload(
    target: Entity,
    row: &PaletteRow,
    open_target: Option<vmux_api::open_target::OpenTarget>,
    commands: &mut Commands,
) {
    match row.kind {
        PaletteRowKind::File => {
            commands.trigger(UiInput {
                webview: target,
                payload: OpenRequest {
                    value: format!("file://{}", row.display.file_path),
                    open: open_target,
                },
            });
        }
        PaletteRowKind::Stack => {
            if let Some((pane, index)) = row.tab {
                commands.trigger(UiInput {
                    webview: target,
                    payload: SwitchTabRequest { pane, index },
                });
            }
        }
        PaletteRowKind::Command => {
            commands.trigger(UiInput {
                webview: target,
                payload: InvokeRequest {
                    id: row.command_id.clone(),
                    open: open_target,
                },
            });
        }
        PaletteRowKind::Pick => {
            if let Some(pick) = row.pick.clone() {
                commands.trigger(UiInput {
                    webview: target,
                    payload: PickRequest { pick },
                });
            }
        }
        PaletteRowKind::Page
        | PaletteRowKind::Navigate
        | PaletteRowKind::History
        | PaletteRowKind::Search => {
            if !row.display.url.is_empty() {
                commands.trigger(UiInput {
                    webview: target,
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
