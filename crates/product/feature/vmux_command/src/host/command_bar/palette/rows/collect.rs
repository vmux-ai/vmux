use super::super::{PaletteDraftInput, PaletteOpen, PaletteSnapshot};
use super::files::PaletteFileCompletions;
use super::matching::PaletteSearchInput;
use super::mode::PaletteQuery;
use super::prompts::PalettePromptInput;
use super::{PaletteRow, PaletteRowKind, PaletteRowsSnapshot};
use crate::CommandPaletteSurface;
use bevy_ecs::prelude::*;
use vmux_api::command_bar::{CommandBarOpenEvent, HistoryEntry, PaletteMode, PathEntry};

pub(in crate::host::command_bar::palette) type PaletteRowTargets<'w, 's> = Query<
    'w,
    's,
    (
        &'static PaletteOpen,
        &'static PaletteDraftInput,
        &'static PaletteSnapshot,
        &'static mut PaletteRowsSnapshot,
    ),
>;

pub(super) struct PaletteRowRequest<'a> {
    pub(super) state: &'a CommandBarOpenEvent,
    pub(super) completions: &'a [PathEntry],
    pub(super) completions_partial: bool,
    pub(super) completions_total: usize,
    pub(super) history: &'a [HistoryEntry],
    pub(super) query: &'a str,
    pub(super) surface: CommandPaletteSurface,
    pub(super) mode: &'a PaletteMode,
    pub(super) start_prompt_mode: bool,
}

impl From<PaletteRowRequest<'_>> for Vec<PaletteRow> {
    fn from(request: PaletteRowRequest<'_>) -> Self {
        let is_start = request.surface.is_start();
        if let PaletteMode::Picking(_) = request.mode {
            if request.state.picker_typed {
                return Vec::new();
            }
            let needle = request.query.trim().to_lowercase();
            return request
                .state
                .picks
                .iter()
                .filter(|row| needle.is_empty() || row.label.to_lowercase().contains(&needle))
                .map(PaletteRow::from)
                .collect();
        }
        if matches!(request.mode, PaletteMode::Ex) {
            return Vec::new();
        }
        if request.mode == &PaletteMode::Slash {
            let (name, _) = match PaletteQuery(request.query).slash_token() {
                Some(parts) => parts,
                None if request.query.trim() == "/" => ("", ""),
                None => return Vec::new(),
            };
            let lowered = name.to_lowercase();
            let commands = &request.state.prompt_context.slash_commands;
            if commands
                .iter()
                .any(|command| command.command.name() == lowered && command.delegated)
            {
                return Vec::new();
            }
            return commands
                .iter()
                .filter(|command| command.command.name().starts_with(&lowered))
                .map(PaletteRow::from)
                .collect();
        }
        if PaletteQuery(request.query).only_files() {
            return PaletteFileCompletions(request.completions).merge_rows(
                request.query,
                request.completions_partial,
                request.completions_total,
                Vec::new(),
            );
        }
        if is_start && request.query.trim().is_empty() {
            return Vec::new();
        }
        if request.start_prompt_mode {
            return PalettePromptInput {
                pages: &request.state.pages,
                search_engines: &request.state.search_engines,
            }
            .prompt_rows(request.query);
        }
        let matched = PaletteSearchInput {
            tabs: &request.state.tabs,
            commands: &request.state.commands,
            pages: &request.state.pages,
            history: request.history,
        }
        .search_rows(request.query);
        if !is_start {
            return matched;
        }
        let startup_url = request
            .state
            .pages
            .iter()
            .find(|page| page.startup)
            .map(|page| page.url.trim_end_matches('/'));
        matched
            .into_iter()
            .filter(|item| {
                !matches!(item.kind, PaletteRowKind::Stack | PaletteRowKind::Page)
                    || startup_url != Some(item.display.url.trim_end_matches('/'))
            })
            .collect()
    }
}
