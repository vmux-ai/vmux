use super::super::PaletteSnapshot;
use super::file_rows::PaletteFileRows;
use super::files::PaletteMergedRows;
use super::matching::PaletteSearchRows;
use super::mode::PaletteDraftRules;
use super::prompts::PalettePromptRows;
use super::{PaletteRow, PaletteRowKind};
use crate::CommandPaletteSurface;
use vmux_api::chat::SlashCommandEntry;
use vmux_api::command_bar::{CommandBarOpenEvent, PaletteMode};

pub(super) struct PaletteItemCollector<'a>(pub(super) &'a PaletteSnapshot);

impl PaletteItemCollector<'_> {
    pub(super) fn collect_items(
        &self,
        state: &CommandBarOpenEvent,
        query: &str,
        surface: CommandPaletteSurface,
        mode: &PaletteMode,
        start_prompt_mode: bool,
    ) -> Vec<PaletteRow> {
        let is_start = surface.is_start();
        if let PaletteMode::Picking(_) = mode {
            return PaletteFileRows::picker_rows(state.picker_typed, &state.picks, query);
        }
        if matches!(mode, PaletteMode::Ex) {
            return Vec::new();
        }
        if mode == &PaletteMode::Slash {
            return Self::slash_rows(query, &state.prompt_context.slash_commands);
        }
        if PaletteDraftRules::only_files(query) {
            return PaletteMergedRows::merge_file_rows(
                query,
                &self.0.completions,
                self.0.completions_partial,
                self.0.completions_total as usize,
                Vec::new(),
            );
        }
        if is_start && query.trim().is_empty() {
            return Vec::new();
        }
        if start_prompt_mode {
            return PalettePromptRows::prompt_rows(&state.pages, &state.search_engines, query);
        }
        let matched = PaletteSearchRows::search_rows(
            query,
            &state.tabs,
            &state.commands,
            &state.pages,
            &self.0.history,
        );
        if !is_start {
            return matched;
        }
        let startup_url = state
            .pages
            .iter()
            .find(|page| page.startup)
            .map(|page| page.url.trim_end_matches('/'));
        let mut kept = Vec::with_capacity(matched.len());
        for item in matched {
            if matches!(item.kind, PaletteRowKind::Stack | PaletteRowKind::Page)
                && startup_url == Some(item.display.url.trim_end_matches('/'))
            {
                continue;
            }
            kept.push(item);
        }
        kept
    }

    pub(super) fn slash_rows(query: &str, commands: &[SlashCommandEntry]) -> Vec<PaletteRow> {
        let (name, _) = match PaletteDraftRules::slash_token(query) {
            Some(parts) => parts,
            None if query.trim() == "/" => ("", ""),
            None => return Vec::new(),
        };
        let lowered = name.to_lowercase();
        let mut matching = Vec::new();
        for command in commands {
            if command.command.name().starts_with(&lowered) {
                matching.push(command);
            }
        }
        if commands
            .iter()
            .any(|command| command.command.name() == lowered && command.delegated)
        {
            return Vec::new();
        }
        let mut rows = Vec::new();
        for command in matching {
            rows.push(PaletteFileRows::slash_row(
                command.command.name().to_string(),
                command.description.clone(),
            ));
        }
        rows
    }
}
