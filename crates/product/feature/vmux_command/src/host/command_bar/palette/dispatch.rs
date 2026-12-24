use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::command_bar::{
    CommandBarPick, CommandPaletteActivateRequest, CommandPaletteSubmitRequest, ExRequest,
    InvokeRequest, OpenRequest, PaletteMode, PickRequest, SwitchTabRequest,
};
use vmux_api::prompt_media::ChatAttachPaths;
use vmux_ecs::launcher::{CommandBarContribution, CommandBarContributionActivated};

use super::rows::{PaletteQuery, PaletteRow, PaletteRowKind, PaletteRowsSnapshot};
use super::{
    PaletteContributionRows, PaletteDraftInput, PaletteDrafts, PaletteOpen, PaletteSnapshot,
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
            .add_observer(activate)
            .add_observer(apply_row);
    }
}

#[derive(EntityEvent)]
struct DispatchPaletteRow {
    #[event_target]
    target: Entity,
    row: PaletteRow,
    open_target: Option<vmux_api::open_target::OpenTarget>,
}

#[derive(SystemParam)]
struct PaletteDispatch<'w, 's> {
    contributions: Query<'w, 's, &'static CommandBarContribution>,
    commands: Commands<'w, 's>,
}

impl PaletteDispatch<'_, '_> {
    fn should_activate_selected(
        rows: &PaletteRowsSnapshot,
        opened: &PaletteOpen,
        input: &PaletteDraftInput,
        clamped: usize,
    ) -> bool {
        let Some(selected_row) = rows.items.get(clamped) else {
            return false;
        };
        if input.surface.is_start() {
            if rows.mode == PaletteMode::Slash && rows.items.is_empty() {
                return false;
            }
            if input.query.trim().is_empty() {
                return false;
            }
            if rows.numbered {
                return true;
            }
            if rows.start_prompt_mode {
                return input.navigating || selected_row.prompt_target_matches(&input.query);
            }
        } else if matches!(rows.mode, PaletteMode::Picking(_)) {
            return !opened.0.picker_typed;
        } else if matches!(rows.mode, PaletteMode::Ex) {
            return input.navigating;
        }
        selected_row.beats_guessed_url(&input.query)
            || !PaletteQuery(&input.query)
                .opens_typed_url_on_enter(opened.0.target, input.navigating)
    }

    fn submit_fallback(
        &mut self,
        target: Entity,
        opened: &PaletteOpen,
        input: &mut PaletteDraftInput,
        rows: &PaletteRowsSnapshot,
        clamped: usize,
    ) {
        if let PaletteMode::Picking(picker) = &rows.mode {
            if opened.0.picker_typed {
                PaletteDrafts::bump_close_revision(input);
                self.commands.trigger(CommandBarDismiss::new(target, true));
                let payload = PickRequest {
                    pick: CommandBarPick::Typed {
                        picker: picker.clone(),
                        value: input.query.trim().to_string(),
                    },
                };
                self.commands.trigger(vmux_ecs::UiEvent {
                    page: target,
                    payload,
                });
            }
            return;
        }
        if matches!(rows.mode, PaletteMode::Ex) {
            if let Some(line) = PaletteQuery(&input.query).parse_ex_line() {
                PaletteDrafts::bump_close_revision(input);
                self.commands.trigger(CommandBarDismiss::new(target, true));
                self.commands.trigger(vmux_ecs::UiEvent {
                    page: target,
                    payload: ExRequest { line },
                });
            }
            return;
        }
        let closes = !rows
            .items
            .get(clamped)
            .is_some_and(|row| row.beats_guessed_url(&input.query))
            && PaletteQuery(&input.query)
                .opens_typed_url_on_enter(opened.0.target, input.navigating);
        if !closes && (PaletteQuery(&input.query).only_files() || input.query.is_empty()) {
            return;
        }
        if closes {
            PaletteDrafts::bump_close_revision(input);
            self.commands.trigger(CommandBarDismiss::new(target, true));
        }
        let payload = OpenRequest {
            value: input.query.clone(),
            open: opened.0.target,
        };
        self.commands.trigger(vmux_ecs::UiEvent {
            page: target,
            payload,
        });
    }
}

fn apply_row(trigger: On<DispatchPaletteRow>, mut commands: Commands) {
    let event = trigger.event();
    let target = event.target;
    let row = &event.row;
    let open_target = event.open_target;
    match row.kind {
        PaletteRowKind::File => {
            let value = vmux_path::FileUrl::from_path(
                std::path::Path::new(&row.display.file_path),
                None,
                None,
                None,
            );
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
    mut palettes: Query<(
        &PaletteOpen,
        &mut PaletteDraftInput,
        &PaletteSnapshot,
        &PaletteRowsSnapshot,
        &PaletteContributionRows,
    )>,
    mut dispatch: PaletteDispatch,
) {
    let target = trigger.event().page;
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
        && let Ok(contribution) = dispatch.contributions.get(entity)
    {
        dispatch.commands.trigger(CommandBarContributionActivated {
            target: entity,
            webview: target,
            query: input.query.clone(),
            open: opened.0.target,
        });
        if contribution.close {
            dispatch
                .commands
                .trigger(CommandBarDismiss::new(target, true));
        }
        return;
    }
    let clamped = selected.min(rows.items.len().saturating_sub(1));
    let default_target_url = rows
        .default_target
        .as_ref()
        .and_then(PaletteRow::prompt_target_url)
        .unwrap_or_default();
    let attachments = &snapshot.attachments;
    if input.surface.is_start() && input.query.trim().is_empty() && !attachments.is_empty() {
        if opened.0.prompt_context.offline_only && default_target_url.is_empty() {
            return;
        }
        if !default_target_url.is_empty() {
            PaletteDrafts::bump_close_revision(&mut input);
            dispatch
                .commands
                .trigger(CommandBarDismiss::new(target, true));
        }
        let payload = PaletteDrafts::prompt_request("", default_target_url, attachments);
        dispatch.commands.trigger(vmux_ecs::UiEvent {
            page: target,
            payload,
        });
        return;
    }
    if PaletteDispatch::should_activate_selected(rows, opened, &input, clamped) {
        let payload = CommandPaletteActivateRequest {
            open_id,
            index: clamped as u32,
        };
        dispatch.commands.trigger(vmux_ecs::UiEvent {
            page: target,
            payload,
        });
        return;
    }
    if input.surface.is_start() {
        if rows.mode == PaletteMode::Slash && rows.items.is_empty() || rows.numbered {
            return;
        }
        if rows.start_prompt_mode {
            if opened.0.prompt_context.offline_only && default_target_url.is_empty() {
                return;
            }
            PaletteDrafts::bump_close_revision(&mut input);
            dispatch
                .commands
                .trigger(CommandBarDismiss::new(target, true));
            let payload =
                PaletteDrafts::prompt_request(input.query.trim(), default_target_url, attachments);
            dispatch.commands.trigger(vmux_ecs::UiEvent {
                page: target,
                payload,
            });
            return;
        }
    }
    dispatch.submit_fallback(target, opened, &mut input, rows, clamped);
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
    mut dispatch: PaletteDispatch,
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
        .and_then(|offset| contributed.0.get(offset).copied())
        && let Ok(contribution) = dispatch.contributions.get(entity)
    {
        dispatch.commands.trigger(CommandBarContributionActivated {
            target: entity,
            webview: target,
            query: input.query.clone(),
            open: opened.0.target,
        });
        if contribution.close {
            dispatch
                .commands
                .trigger(CommandBarDismiss::new(target, true));
        }
        return;
    }
    let Some(row) = rows.items.get(index) else {
        return;
    };
    let attachments = &snapshot.attachments;
    if input.surface.is_start()
        && PaletteQuery(&input.query).only_files()
        && row.kind == PaletteRowKind::File
    {
        if row.display.directory {
            PaletteDrafts::replace_query(&mut input, &format!("@{}", row.display.file_path));
        } else {
            let path = row.display.file_path.clone();
            PaletteDrafts::replace_query(&mut input, "");
            dispatch.commands.trigger(vmux_ecs::UiEvent {
                page: target,
                payload: ChatAttachPaths { paths: vec![path] },
            });
        }
        return;
    }
    if (PaletteQuery(&input.query).is_prompt() || !attachments.is_empty())
        && let Some(target_url) = row.prompt_target_url()
    {
        if opened.0.prompt_context.offline_only && !row.page_is_local {
            return;
        }
        PaletteDrafts::bump_close_revision(&mut input);
        dispatch
            .commands
            .trigger(CommandBarDismiss::new(target, true));
        if row.prompt_target_matches(&input.query) && attachments.is_empty() {
            dispatch.commands.trigger(vmux_ecs::UiEvent {
                page: target,
                payload: OpenRequest {
                    value: target_url.to_string(),
                    open: opened.0.target,
                },
            });
        } else {
            dispatch.commands.trigger(vmux_ecs::UiEvent {
                page: target,
                payload: PaletteDrafts::prompt_request(input.query.trim(), target_url, attachments),
            });
        }
        return;
    }
    if row.kind == PaletteRowKind::Slash {
        PaletteDrafts::replace_query(&mut input, &format!("/{} ", row.slash_name));
        return;
    }
    PaletteDrafts::bump_close_revision(&mut input);
    dispatch
        .commands
        .trigger(CommandBarDismiss::new(target, true));
    dispatch.commands.trigger(DispatchPaletteRow {
        target,
        row: row.clone(),
        open_target: opened.0.target,
    });
}
