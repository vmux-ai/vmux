use super::{PaletteDraftInput, PaletteOpen, PaletteSnapshot};
use crate::CommandPaletteSurface;
use bevy_ecs::prelude::Component;
use collect::PaletteRowRequest;
pub(super) use collect::PaletteRowTargets;
use files::PalettePages;
use item_rows::PaletteComposerInput;
use mode::PaletteOpenSpec;
pub(crate) use mode::PaletteQuery;
use prompts::PalettePromptInput;
use vmux_api::command_bar::{
    CommandBarOpenEvent, CommandBarPick, CommandBarResultItem, CommandPaletteComposer,
    CommandPaletteProjection, PaletteMode, ProviderHealth,
};
use vmux_api::{PageIcon, VmuxRoute};
use vmux_ui::i18n::translate;

mod collect;
mod files;
mod item_rows;
mod matching;
mod mode;
mod prompts;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum PaletteRowKind {
    Pick,
    Stack,
    Command,
    Page,
    Navigate,
    Search,
    File,
    History,
    Slash,
    #[default]
    Disabled,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct PaletteRow {
    pub(super) kind: PaletteRowKind,
    pub(super) display: CommandBarResultItem,
    pub(super) pick: Option<CommandBarPick>,
    pub(super) tab: Option<(u64, usize)>,
    pub(super) command_id: String,
    pub(super) command_name: String,
    pub(super) slash_name: String,
    pub(super) search_query: String,
    pub(super) page_title: String,
    pub(super) page_icon: PageIcon,
    pub(super) page_shortcut: String,
    pub(super) page_is_local: bool,
    pub(super) page_health: ProviderHealth,
    pub(super) page_detail: String,
    pub(super) prompt_target: bool,
    pub(super) prompt_hint: bool,
    pub(super) is_url: bool,
}

impl PaletteRow {
    pub(super) fn navigate(url: String, is_url: bool) -> Self {
        Self::from((url, is_url))
    }

    pub(super) fn apply_prompt_hint(&mut self, prompt_hint: bool) {
        self.prompt_hint = prompt_hint;
        if prompt_hint {
            self.display.title = format!("Ask {}", self.page_title);
            self.display.subtitle.clear();
            self.display.trailing = translate("command-prompt");
        } else {
            self.display.title.clone_from(&self.page_title);
            self.display.subtitle.clone_from(&self.display.url);
            self.display.trailing = if self.page_shortcut.is_empty() {
                translate("command-new-tab")
            } else {
                self.page_shortcut.clone()
            };
        }
    }

    pub(super) fn prompt_target_url(&self) -> Option<&str> {
        (self.kind == PaletteRowKind::Page && self.prompt_target)
            .then_some(self.display.url.as_str())
    }

    pub(super) fn prompt_target_matches(&self, query: &str) -> bool {
        if self.kind != PaletteRowKind::Page || !self.prompt_target {
            return false;
        }
        let search_lower = query.trim().to_lowercase();
        !search_lower.is_empty()
            && (self.page_title.to_lowercase().contains(&search_lower)
                || self.display.url.to_lowercase().contains(&search_lower))
    }

    pub(super) fn beats_guessed_url(&self, query: &str) -> bool {
        let query = query.trim();
        match self.kind {
            PaletteRowKind::Page => {
                query.starts_with("vmux://") && self.display.url.starts_with(query)
            }
            PaletteRowKind::File => {
                if self.display.directory || query.contains("://") {
                    return false;
                }
                let name = self
                    .display
                    .file_path
                    .rsplit('/')
                    .next()
                    .unwrap_or(&self.display.file_path);
                name.eq_ignore_ascii_case(query)
            }
            _ => false,
        }
    }

    pub(super) fn text_over(&self, query: &str) -> Option<String> {
        if self.kind == PaletteRowKind::File {
            return None;
        }
        let text = match self.kind {
            PaletteRowKind::Command => format!("> {}", self.command_name),
            PaletteRowKind::Slash => format!("/{} ", self.slash_name),
            PaletteRowKind::Pick => self.display.title.clone(),
            PaletteRowKind::Navigate | PaletteRowKind::Stack => self.display.url.clone(),
            PaletteRowKind::Search => self.search_query.clone(),
            PaletteRowKind::Page => self.page_title.clone(),
            PaletteRowKind::History => self.display.title.clone(),
            PaletteRowKind::File => self.display.file_path.clone(),
            PaletteRowKind::Disabled => query.to_string(),
        };
        (text != query).then_some(text)
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub(super) struct PaletteRowsSnapshot {
    pub(super) items: Vec<PaletteRow>,
    pub(super) prompt_targets: Vec<PaletteRow>,
    pub(super) default_target: Option<PaletteRow>,
    pub(super) ghost: String,
    pub(super) start_prompt_mode: bool,
    pub(super) numbered: bool,
    pub(super) mode: PaletteMode,
}

impl PaletteRowsSnapshot {
    pub(super) fn build(
        opened: &PaletteOpen,
        draft: &PaletteDraftInput,
        snapshot: &PaletteSnapshot,
        query: &str,
    ) -> Self {
        let state = &opened.0;
        let is_start = draft.surface.is_start();
        let mode = PaletteOpenSpec(state).mode(query);
        let prompt_targets = PalettePages(&state.pages).prompt_targets("");
        let offline_only = state.prompt_context.offline_only;
        let default_target = prompt_targets
            .iter()
            .find(|item| {
                (!offline_only || item.page_is_local)
                    && item.prompt_target_url() == Some(draft.target_url.as_str())
            })
            .cloned()
            .or_else(|| {
                if offline_only {
                    prompt_targets
                        .iter()
                        .find(|item| item.page_is_local)
                        .cloned()
                } else {
                    prompt_targets.first().cloned()
                }
            });
        let prompt_mode = matches!(mode, PaletteMode::Search) && PaletteQuery(query).is_prompt();
        let start_prompt_mode = is_start && prompt_mode;

        let mut items = Vec::<PaletteRow>::from(PaletteRowRequest {
            state,
            completions: &snapshot.completions,
            completions_partial: snapshot.completions_partial,
            completions_total: snapshot.completions_total as usize,
            history: &snapshot.history,
            query,
            surface: draft.surface,
            mode: &mode,
            start_prompt_mode,
        });
        if start_prompt_mode {
            let visible_targets: Vec<_> = prompt_targets
                .iter()
                .filter(|item| !offline_only || item.page_is_local)
                .cloned()
                .collect();
            PalettePromptInput::prepend_targets(
                &mut items,
                default_target.as_ref(),
                &visible_targets,
                query,
            );
        } else if prompt_mode
            && let Some(target) = default_target.as_ref()
            && !target.prompt_target_matches(query)
        {
            let at = items
                .iter()
                .position(|item| {
                    matches!(item.kind, PaletteRowKind::Navigate | PaletteRowKind::Search)
                })
                .unwrap_or(items.len());
            items.insert(at, target.clone());
        }
        for item in &mut items {
            let show_hint = prompt_mode
                && item.prompt_target_url().is_some()
                && !item.prompt_target_matches(query);
            if item.kind == PaletteRowKind::Page && item.prompt_hint != show_hint {
                item.apply_prompt_hint(show_hint);
            }
        }

        Self {
            items,
            prompt_targets,
            default_target,
            ghost: String::new(),
            start_prompt_mode,
            numbered: state.picker_numbered,
            mode,
        }
    }
}

pub(super) struct PaletteProjectionInput<'a> {
    pub(super) items: &'a [PaletteRow],
    pub(super) prompt_targets: &'a [PaletteRow],
    pub(super) default_target: Option<&'a PaletteRow>,
    pub(super) ghost: &'a str,
    pub(super) start_prompt_mode: bool,
    pub(super) numbered: bool,
    pub(super) mode: &'a PaletteMode,
    pub(super) state: &'a CommandBarOpenEvent,
    pub(super) query: &'a str,
    pub(super) selected: usize,
    pub(super) navigating: bool,
    pub(super) surface: CommandPaletteSurface,
}

impl From<PaletteProjectionInput<'_>> for (CommandPaletteProjection, CommandPaletteComposer) {
    fn from(input: PaletteProjectionInput<'_>) -> Self {
        let selected = input.selected.min(input.items.len().saturating_sub(1));
        let active = input.items.get(selected);
        let navigating = if input.navigating { active } else { None };
        let effective_target = input
            .items
            .get(selected)
            .filter(|item| item.prompt_target_url().is_some())
            .or(input.default_target);
        let composer = CommandPaletteComposer::from(PaletteComposerInput {
            state: input.state,
            prompt_targets: input.prompt_targets,
            target: effective_target,
        });
        let accent_agent = if !composer.model_agent_key.is_empty() {
            Some(composer.model_agent_key.clone())
        } else if !composer.permission_agent_key.is_empty() {
            Some(composer.permission_agent_key.clone())
        } else {
            VmuxRoute::parse(&composer.agent_url).and_then(|route| {
                url::form_urlencoded::parse(route.query()?.as_bytes()).find_map(|(key, value)| {
                    (key == "agent" && !value.is_empty()).then(|| value.into_owned())
                })
            })
        };
        let row_text = if input.start_prompt_mode {
            None
        } else {
            navigating.and_then(|item| item.text_over(input.query))
        };
        let rows = input
            .items
            .iter()
            .map(|item| item.display.clone())
            .collect();
        let prompt_targets = input
            .prompt_targets
            .iter()
            .map(|item| item.display.clone())
            .collect();
        let projection = CommandPaletteProjection {
            query: input.query.to_string(),
            rows,
            selected: selected as u32,
            navigating: input.navigating,
            row_text,
            placeholder: PaletteOpenSpec(input.state).placeholder(input.mode, input.surface),
            glyph: PaletteRowKind::glyph(navigating, input.mode, input.numbered),
            numbered: input.numbered,
            numbered_count: 0,
            context_label: input.state.context_label.clone(),
            accent_agent,
            composer: composer.clone(),
            prompt_targets,
            default_target: input.default_target.map(|row| row.display.clone()),
            ghost: input.ghost.to_string(),
            start_prompt_mode: input.start_prompt_mode,
            mode: input.mode.clone(),
            mode_label: input.state.picker_label.clone(),
            ..Default::default()
        };
        (projection, composer)
    }
}
