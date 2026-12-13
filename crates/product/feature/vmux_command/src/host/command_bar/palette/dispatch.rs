use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::command_bar::{
    CommandBarPick, CommandPaletteActivateRequest, CommandPaletteSubmitRequest, ExRequest,
    InvokeRequest, OpenRequest, PaletteMode, PickRequest, SwitchTabRequest,
};
use vmux_api::prompt_media::ChatAttachPaths;
use vmux_ecs::launcher::{CommandBarContribution, CommandBarContributionActivated};

use super::rows::{
    PaletteDraftRules, PaletteOpenMode, PaletteRow, PaletteRowActivation, PaletteRowKind,
    PaletteRowsSnapshot, PaletteRowsView,
};
use super::{
    PaletteContributionRows, PaletteDraftControl, PaletteDraftInput, PaletteOpen, PaletteSnapshot,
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

#[derive(SystemParam)]
struct PaletteFallbackDispatcher<'w, 's> {
    commands: Commands<'w, 's>,
}

impl PaletteFallbackDispatcher<'_, '_> {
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
                PaletteDraftControl(input).bump_close_revision();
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
            if let Some(line) = PaletteOpenMode::parse_ex_line(&input.query) {
                PaletteDraftControl(input).bump_close_revision();
                self.commands.trigger(CommandBarDismiss::new(target, true));
                self.commands.trigger(vmux_ecs::UiEvent {
                    page: target,
                    payload: ExRequest { line },
                });
            }
            return;
        }
        let closes =
            !PaletteRowActivation::row_beats_guessed_url(rows.items.get(clamped), &input.query)
                && PaletteDraftRules::opens_typed_url_on_enter(
                    &input.query,
                    opened.0.target,
                    input.navigating,
                );
        if !closes && (PaletteDraftRules::only_files(&input.query) || input.query.is_empty()) {
            return;
        }
        if closes {
            PaletteDraftControl(input).bump_close_revision();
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

#[derive(SystemParam)]
struct PaletteRowDispatcher<'w, 's> {
    commands: Commands<'w, 's>,
}

impl PaletteRowDispatcher<'_, '_> {
    fn dispatch_row(
        &mut self,
        target: Entity,
        row: &PaletteRow,
        open_target: Option<vmux_api::open_target::OpenTarget>,
    ) {
        match row.kind {
            PaletteRowKind::File => {
                let value = vmux_path::FileUrl::from_path(
                    std::path::Path::new(&row.display.file_path),
                    None,
                    None,
                    None,
                );
                self.commands.trigger(vmux_ecs::UiEvent {
                    page: target,
                    payload: OpenRequest {
                        value,
                        open: open_target,
                    },
                });
            }
            PaletteRowKind::Stack => {
                if let Some((pane, index)) = row.tab {
                    self.commands.trigger(vmux_ecs::UiEvent {
                        page: target,
                        payload: SwitchTabRequest { pane, index },
                    });
                }
            }
            PaletteRowKind::Command => {
                self.commands.trigger(vmux_ecs::UiEvent {
                    page: target,
                    payload: InvokeRequest {
                        id: row.command_id.clone(),
                        open: open_target,
                    },
                });
            }
            PaletteRowKind::Pick => {
                if let Some(pick) = row.pick.clone() {
                    self.commands.trigger(vmux_ecs::UiEvent {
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
                    self.commands.trigger(vmux_ecs::UiEvent {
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
}

fn submit_input(
    trigger: On<vmux_ecs::UiEvent<CommandPaletteSubmitRequest>>,
    mut palettes: SubmitPalettes,
    contributions: Query<&CommandBarContribution>,
    mut dispatcher: PaletteFallbackDispatcher,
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
        && let Ok(contribution) = contributions.get(entity)
    {
        dispatcher
            .commands
            .trigger(CommandBarContributionActivated {
                target: entity,
                webview: target,
                query: input.query.clone(),
                open: opened.0.target,
            });
        if contribution.close {
            dispatcher
                .commands
                .trigger(CommandBarDismiss::new(target, true));
        }
        return;
    }
    let clamped = PaletteRowsView(rows).selected(selected);
    let attachments = &snapshot.attachments;
    if input.surface.is_start() && input.query.trim().is_empty() && !attachments.is_empty() {
        let target_url = PaletteRowsView(rows).default_prompt_target();
        if opened.0.prompt_context.offline_only && target_url.is_empty() {
            return;
        }
        if !target_url.is_empty() {
            PaletteDraftControl(&mut input).bump_close_revision();
            dispatcher
                .commands
                .trigger(CommandBarDismiss::new(target, true));
        }
        let payload = PaletteDraftControl::prompt_request("", target_url, attachments);
        dispatcher.commands.trigger(vmux_ecs::UiEvent {
            page: target,
            payload,
        });
        return;
    }
    if PaletteRowActivation(rows).should_activate_selected(opened, &input, clamped) {
        let payload = CommandPaletteActivateRequest {
            open_id,
            index: clamped as u32,
        };
        dispatcher.commands.trigger(vmux_ecs::UiEvent {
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
            let target_url = PaletteRowsView(rows).default_prompt_target();
            if opened.0.prompt_context.offline_only && target_url.is_empty() {
                return;
            }
            PaletteDraftControl(&mut input).bump_close_revision();
            dispatcher
                .commands
                .trigger(CommandBarDismiss::new(target, true));
            let payload =
                PaletteDraftControl::prompt_request(input.query.trim(), target_url, attachments);
            dispatcher.commands.trigger(vmux_ecs::UiEvent {
                page: target,
                payload,
            });
            return;
        }
    }
    dispatcher.submit_fallback(target, opened, &mut input, rows, clamped);
}

fn activate(
    trigger: On<vmux_ecs::UiEvent<CommandPaletteActivateRequest>>,
    mut palettes: SubmitPalettes,
    contributions: Query<&CommandBarContribution>,
    mut dispatcher: PaletteRowDispatcher,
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
        && let Ok(contribution) = contributions.get(entity)
    {
        dispatcher
            .commands
            .trigger(CommandBarContributionActivated {
                target: entity,
                webview: target,
                query: input.query.clone(),
                open: opened.0.target,
            });
        if contribution.close {
            dispatcher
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
        && PaletteDraftRules::only_files(&input.query)
        && row.kind == PaletteRowKind::File
    {
        if row.display.directory {
            PaletteDraftControl(&mut input).replace_query(&format!("@{}", row.display.file_path));
        } else {
            let path = row.display.file_path.clone();
            PaletteDraftControl(&mut input).replace_query("");
            dispatcher.commands.trigger(vmux_ecs::UiEvent {
                page: target,
                payload: ChatAttachPaths { paths: vec![path] },
            });
        }
        return;
    }
    if (PaletteDraftRules::is_prompt(&input.query) || !attachments.is_empty())
        && let Some(target_url) = PaletteRowActivation::prompt_target_url(row)
    {
        if opened.0.prompt_context.offline_only && !row.page_is_local {
            return;
        }
        PaletteDraftControl(&mut input).bump_close_revision();
        dispatcher
            .commands
            .trigger(CommandBarDismiss::new(target, true));
        if PaletteRowActivation::prompt_target_matches(row, &input.query) && attachments.is_empty()
        {
            dispatcher.commands.trigger(vmux_ecs::UiEvent {
                page: target,
                payload: OpenRequest {
                    value: target_url.to_string(),
                    open: opened.0.target,
                },
            });
        } else {
            dispatcher.commands.trigger(vmux_ecs::UiEvent {
                page: target,
                payload: PaletteDraftControl::prompt_request(
                    input.query.trim(),
                    target_url,
                    attachments,
                ),
            });
        }
        return;
    }
    if row.kind == PaletteRowKind::Slash {
        PaletteDraftControl(&mut input).replace_query(&format!("/{} ", row.slash_name));
        return;
    }
    PaletteDraftControl(&mut input).bump_close_revision();
    dispatcher
        .commands
        .trigger(CommandBarDismiss::new(target, true));
    dispatcher.dispatch_row(target, row, opened.0.target);
}
