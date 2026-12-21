use super::super::{PaletteDraftInput, PaletteOpen, PaletteSnapshot};
use super::files::PaletteFileCompletions;
use super::matching::PaletteSearchInput;
use super::mode::PaletteQuery;
use super::prompts::PalettePromptInput;
use super::{PaletteRow, PaletteRowKind, PaletteRowsSnapshot};
use crate::CommandPaletteSurface;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::chat::SlashCommandEntry;
use vmux_api::command_bar::{CommandBarOpenEvent, PaletteMode};

#[derive(SystemParam)]
pub(in crate::host::command_bar::palette) struct PaletteRowCollector<'w, 's> {
    pub(in crate::host::command_bar::palette) palettes: Query<
        'w,
        's,
        (
            &'static PaletteOpen,
            &'static PaletteDraftInput,
            &'static PaletteSnapshot,
            &'static mut PaletteRowsSnapshot,
        ),
    >,
}

impl PaletteRowCollector<'_, '_> {
    pub(super) fn collect_items(
        snapshot: &PaletteSnapshot,
        state: &CommandBarOpenEvent,
        query: &str,
        surface: CommandPaletteSurface,
        mode: &PaletteMode,
        start_prompt_mode: bool,
    ) -> Vec<PaletteRow> {
        let is_start = surface.is_start();
        if let PaletteMode::Picking(_) = mode {
            if state.picker_typed {
                return Vec::new();
            }
            let needle = query.trim().to_lowercase();
            return state
                .picks
                .iter()
                .filter(|row| needle.is_empty() || row.label.to_lowercase().contains(&needle))
                .map(PaletteRow::from)
                .collect();
        }
        if matches!(mode, PaletteMode::Ex) {
            return Vec::new();
        }
        if mode == &PaletteMode::Slash {
            return Self::slash_rows(query, &state.prompt_context.slash_commands);
        }
        if PaletteQuery(query).only_files() {
            return PaletteFileCompletions(&snapshot.completions).merge_rows(
                query,
                snapshot.completions_partial,
                snapshot.completions_total as usize,
                Vec::new(),
            );
        }
        if is_start && query.trim().is_empty() {
            return Vec::new();
        }
        if start_prompt_mode {
            return PalettePromptInput {
                pages: &state.pages,
                search_engines: &state.search_engines,
            }
            .prompt_rows(query);
        }
        let matched = PaletteSearchInput {
            tabs: &state.tabs,
            commands: &state.commands,
            pages: &state.pages,
            history: &snapshot.history,
        }
        .search_rows(query);
        if !is_start {
            return matched;
        }
        let startup_url = state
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

    pub(super) fn slash_rows(query: &str, commands: &[SlashCommandEntry]) -> Vec<PaletteRow> {
        let (name, _) = match PaletteQuery(query).slash_token() {
            Some(parts) => parts,
            None if query.trim() == "/" => ("", ""),
            None => return Vec::new(),
        };
        let lowered = name.to_lowercase();
        if commands
            .iter()
            .any(|command| command.command.name() == lowered && command.delegated)
        {
            return Vec::new();
        }
        commands
            .iter()
            .filter(|command| command.command.name().starts_with(&lowered))
            .map(PaletteRow::from)
            .collect()
    }
}
