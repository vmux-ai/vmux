use super::files::FileCompletionMerge;
use super::matching::{PaletteSearchInput, SearchQuery};
use super::mode::PaletteQuery;
use super::prompts::{PalettePromptInput, PromptRowsQuery};
use super::{PaletteRow, PaletteRowKind};
use crate::CommandPaletteSurface;
use vmux_api::command_bar::{CommandBarOpenEvent, HistoryEntry, PaletteMode, PathEntry};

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
        let is_start = request.surface == CommandPaletteSurface::Start;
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
            let (name, _) = match Option::<(&str, &str)>::from(PaletteQuery(request.query)) {
                Some(parts) => parts,
                None if request.query.trim() == "/" => ("", ""),
                None => return Vec::new(),
            };
            let lowered = name.to_lowercase();
            let commands = &request.state.prompt_context.slash_commands;
            if commands
                .iter()
                .any(|command| command.command.as_ref() == lowered && command.delegated)
            {
                return Vec::new();
            }
            return commands
                .iter()
                .filter(|command| command.command.as_ref().starts_with(&lowered))
                .map(PaletteRow::from)
                .collect();
        }
        if request.query.trim_start().starts_with('@') {
            return Self::from(FileCompletionMerge {
                entries: request.completions,
                query: request.query,
                partial: request.completions_partial,
                total: request.completions_total,
                matched: Vec::new(),
            });
        }
        if is_start && request.query.trim().is_empty() {
            return Vec::new();
        }
        if request.start_prompt_mode {
            return Self::from(PromptRowsQuery {
                input: PalettePromptInput {
                    pages: &request.state.pages,
                    search_engines: &request.state.search_engines,
                },
                query: request.query,
            });
        }
        let matched = Self::from(SearchQuery {
            input: PaletteSearchInput {
                tabs: &request.state.tabs,
                commands: &request.state.commands,
                pages: &request.state.pages,
                history: request.history,
            },
            query: request.query,
        });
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
