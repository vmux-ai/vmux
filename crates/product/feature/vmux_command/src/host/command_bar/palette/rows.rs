use super::{PaletteDraftInput, PaletteOpen, PaletteSnapshot};
use bevy_ecs::prelude::Component;
use collect::PaletteItemCollector;
use files::PaletteMergedRows;
use item_rows::PaletteItemRows;
pub(crate) use mode::{PaletteDraftRules, PaletteOpenMode};
use presentation::PaletteRowPresentation;
use prompts::PalettePromptRows;
use vmux_api::PageIcon;
use vmux_api::command_bar::{
    AgentModels, AgentModes, CommandBarPick, CommandBarResultItem, CommandPaletteAgent,
    CommandPaletteComposer, CommandPaletteProjection, PaletteMode, ProviderHealth,
};
use vmux_api::space::ProjectRow;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

mod collect;
mod file_rows;
mod files;
mod item_rows;
mod matching;
mod mode;
mod nav_rows;
mod presentation;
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

pub(super) struct PaletteRowsBuilder<'a>(pub(super) &'a PaletteOpen);

impl PaletteRowsBuilder<'_> {
    pub(super) fn build(
        &self,
        draft: &PaletteDraftInput,
        snapshot: &PaletteSnapshot,
        query: &str,
    ) -> PaletteRowsSnapshot {
        let state = &self.0.0;
        let is_start = draft.surface.is_start();
        let mode = PaletteOpenMode(self.0).mode(query);
        let prompt_targets = PaletteMergedRows::prompt_targets(&state.pages, "");
        let offline_only = state.prompt_context.offline_only;
        let default_target = prompt_targets
            .iter()
            .find(|item| {
                (!offline_only || item.page_is_local)
                    && PaletteRowActivation::prompt_target_url(item)
                        == Some(draft.target_url.as_str())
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
        let prompt_mode =
            matches!(mode, PaletteMode::Search) && PaletteDraftRules::is_prompt(query);
        let start_prompt_mode = is_start && prompt_mode;

        let mut items = PaletteItemCollector(snapshot).collect_items(
            state,
            query,
            draft.surface,
            &mode,
            start_prompt_mode,
        );
        if start_prompt_mode {
            let visible_targets: Vec<_> = prompt_targets
                .iter()
                .filter(|item| !offline_only || item.page_is_local)
                .cloned()
                .collect();
            PalettePromptRows::prepend_targets(
                &mut items,
                default_target.as_ref(),
                &visible_targets,
                query,
            );
        } else if prompt_mode {
            PaletteRowPresentation::insert_target(&mut items, default_target.as_ref(), query);
        }
        for item in &mut items {
            let show_hint = prompt_mode
                && PaletteRowActivation::prompt_target_url(item).is_some()
                && !PaletteRowActivation::prompt_target_matches(item, query);
            if item.kind == PaletteRowKind::Page && item.prompt_hint != show_hint {
                PaletteItemRows::apply_prompt_hint(item, show_hint);
            }
        }

        PaletteRowsSnapshot {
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

pub(super) struct PaletteRowsView<'a>(pub(super) &'a PaletteRowsSnapshot);

impl<'a> PaletteRowsView<'a> {
    pub(super) fn selected(&self, stored: usize) -> usize {
        stored.min(self.0.items.len().saturating_sub(1))
    }

    pub(super) fn effective_target(&self, selected: usize) -> Option<&'a PaletteRow> {
        self.0
            .items
            .get(selected)
            .filter(|item| PaletteRowActivation::prompt_target_url(item).is_some())
            .or(self.0.default_target.as_ref())
    }

    pub(super) fn project_ui(
        &self,
        opened: &PaletteOpen,
        input: &PaletteDraftInput,
    ) -> (CommandPaletteProjection, CommandPaletteComposer) {
        let selected = self.selected(input.selected);
        let active = self.0.items.get(selected);
        let navigating = if input.navigating { active } else { None };
        let effective_target = self.effective_target(selected);
        let composer =
            PaletteComposerBuilder(opened).build(&self.0.prompt_targets, effective_target);
        let accent_agent = PaletteRowPresentation::accent_agent(&composer);
        let row_text = if self.0.start_prompt_mode {
            None
        } else {
            PaletteRowPresentation::row_text_over(navigating, &input.query)
        };
        let mut rows = Vec::with_capacity(self.0.items.len());
        for item in &self.0.items {
            rows.push(item.display.clone());
        }
        let mut prompt_targets = Vec::with_capacity(self.0.prompt_targets.len());
        for item in &self.0.prompt_targets {
            prompt_targets.push(item.display.clone());
        }
        let projection = CommandPaletteProjection {
            query: input.query.clone(),
            rows,
            selected: selected as u32,
            navigating: input.navigating,
            row_text,
            placeholder: PaletteOpenMode(opened).placeholder(&self.0.mode, input.surface),
            glyph: PaletteRowPresentation::glyph_for(navigating, &self.0.mode, self.0.numbered),
            numbered: self.0.numbered,
            numbered_count: 0,
            context_label: opened.0.context_label.clone(),
            accent_agent,
            composer: composer.clone(),
            prompt_targets,
            default_target: self
                .0
                .default_target
                .as_ref()
                .map(|row| row.display.clone()),
            ghost: self.0.ghost.clone(),
            start_prompt_mode: self.0.start_prompt_mode,
            mode: self.0.mode.clone(),
            mode_label: opened.0.picker_label.clone(),
            ..Default::default()
        };
        (projection, composer)
    }

    pub(super) fn default_prompt_target(&self) -> &'a str {
        self.0
            .default_target
            .as_ref()
            .and_then(PaletteRowActivation::prompt_target_url)
            .unwrap_or_default()
    }
}

pub(super) struct PaletteRowActivation<'a>(pub(super) &'a PaletteRowsSnapshot);

impl PaletteRowActivation<'_> {
    pub(super) fn accepts_typed(navigating: bool, item: &PaletteRow, query: &str) -> bool {
        navigating || Self::prompt_target_matches(item, query)
    }

    pub(super) fn should_activate_selected(
        &self,
        opened: &PaletteOpen,
        input: &PaletteDraftInput,
        clamped: usize,
    ) -> bool {
        let Some(selected_row) = self.0.items.get(clamped) else {
            return false;
        };
        if input.surface.is_start() {
            if self.0.mode == PaletteMode::Slash && self.0.items.is_empty() {
                return false;
            }
            if input.query.trim().is_empty() {
                return false;
            }
            if self.0.numbered {
                return true;
            }
            if self.0.start_prompt_mode {
                return Self::accepts_typed(input.navigating, selected_row, &input.query);
            }
        } else if matches!(self.0.mode, PaletteMode::Picking(_)) {
            return !opened.0.picker_typed;
        } else if matches!(self.0.mode, PaletteMode::Ex) {
            return input.navigating;
        }
        Self::row_beats_guessed_url(Some(selected_row), &input.query)
            || !PaletteDraftRules::opens_typed_url_on_enter(
                &input.query,
                opened.0.target,
                input.navigating,
            )
    }

    pub(super) fn row_beats_guessed_url(row: Option<&PaletteRow>, query: &str) -> bool {
        let query = query.trim();
        let Some(row) = row else {
            return false;
        };
        match row.kind {
            PaletteRowKind::Page => {
                query.starts_with("vmux://") && row.display.url.starts_with(query)
            }
            PaletteRowKind::File => {
                if row.display.directory || query.contains("://") {
                    return false;
                }
                let name = row
                    .display
                    .file_path
                    .rsplit('/')
                    .next()
                    .unwrap_or(&row.display.file_path);
                name.eq_ignore_ascii_case(query)
            }
            _ => false,
        }
    }

    pub(super) fn prompt_target_url(item: &PaletteRow) -> Option<&str> {
        if item.kind == PaletteRowKind::Page && item.prompt_target {
            Some(item.display.url.as_str())
        } else {
            None
        }
    }

    pub(super) fn prompt_target_matches(item: &PaletteRow, query: &str) -> bool {
        if item.kind != PaletteRowKind::Page || !item.prompt_target {
            return false;
        }
        let search_lower = query.trim().to_lowercase();
        !search_lower.is_empty()
            && (item.page_title.to_lowercase().contains(&search_lower)
                || item.display.url.to_lowercase().contains(&search_lower))
    }
}

struct PaletteComposerBuilder<'a>(&'a PaletteOpen);

impl PaletteComposerBuilder<'_> {
    fn build(
        &self,
        prompt_targets: &[PaletteRow],
        effective_target: Option<&PaletteRow>,
    ) -> CommandPaletteComposer {
        let state = &self.0.0;
        let context = &state.prompt_context;
        let agent_url = effective_target
            .and_then(PaletteRowActivation::prompt_target_url)
            .unwrap_or_default()
            .to_string();
        let agent_title = match effective_target {
            Some(row) if row.kind == PaletteRowKind::Page => row.page_title.clone(),
            _ => "Agent".to_string(),
        };
        let agents = prompt_targets
            .iter()
            .filter(|item| item.kind == PaletteRowKind::Page)
            .map(|item| CommandPaletteAgent {
                url: item.display.url.clone(),
                title: item.page_title.clone(),
                icon: item.page_icon.clone(),
                is_local: item.page_is_local,
                health: item.page_health,
                detail: item.page_detail.clone(),
            })
            .collect();
        let lookup = AgentOptionsLookup(self.0);
        let (models, modes) = (
            lookup.find_agent_models(&agent_url),
            lookup.find_agent_modes(&agent_url),
        );
        let active_project = ProjectRow::for_directory(&context.projects, &context.cwd)
            .or_else(|| context.projects.iter().find(|project| project.is_active));
        let workspace_label = active_project
            .map(|project| project.label.clone())
            .or_else(|| {
                (!context.workspace_name.is_empty()).then(|| context.workspace_name.clone())
            })
            .unwrap_or_else(|| translate("agent-project-select"));
        let workspace_path = active_project
            .map(|project| project.path.as_str())
            .filter(|path| !path.is_empty())
            .unwrap_or(&context.cwd);
        let workspace_title = if workspace_path.is_empty() {
            translate("agent-project-choose")
        } else {
            format!(
                "{} \u{00b7} {workspace_path}",
                translate("agent-project-choose")
            )
        };
        let branch_label = if context.branch.is_empty() {
            "Git".to_string()
        } else {
            context.branch.clone()
        };
        let branch_title = if context.branch.is_empty() {
            translate("composer-git-repository")
        } else {
            translate_with(
                "composer-branch-name",
                &[("branch", TranslationValue::String(&context.branch))],
            )
        };
        let worktree_title = if context.base_ref.is_empty() {
            "Linked worktree".to_string()
        } else {
            format!("Worktree from {}", context.base_ref)
        };

        CommandPaletteComposer {
            loading: state.pages.is_empty() && state.commands.is_empty(),
            agents,
            agent_title,
            agent_url,
            model_name: AgentOptionsLookup::selected_model_name(models),
            model_options: models.map(|row| row.models.clone()).unwrap_or_default(),
            model_agent_key: models.map(|row| row.agent_key.clone()).unwrap_or_default(),
            model_current_id: models.map(|row| row.selected.clone()).unwrap_or_default(),
            permission_modes: modes.map(|row| row.modes.clone()).unwrap_or_default(),
            permission_agent_key: modes.map(|row| row.agent_key.clone()).unwrap_or_default(),
            permission_current_id: modes.map(|row| row.selected.clone()).unwrap_or_default(),
            permission_name: AgentOptionsLookup::selected_mode_name(modes),
            permission_title: AgentOptionsLookup::selected_mode_title(modes),
            workspace_label,
            workspace_title,
            branch_label,
            branch_title,
            worktree_title,
            project: workspace_path.to_string(),
            projects: context.projects.clone(),
            cwd: context.cwd.clone(),
            is_git_repo: context.is_git_repo,
            is_worktree: context.is_worktree,
            uncommitted: context.uncommitted,
            ahead: context.ahead,
            space_id: context.space_id.clone(),
            offline_only: context.offline_only,
        }
    }
}

struct AgentOptionsLookup<'a>(&'a PaletteOpen);

impl<'a> AgentOptionsLookup<'a> {
    fn find_agent_models(&self, target_url: &str) -> Option<&'a AgentModels> {
        if target_url.is_empty() {
            return None;
        }
        let target = target_url.trim_end_matches('/');
        self.0
            .0
            .agent_models
            .iter()
            .find(|row| row.url.trim_end_matches('/') == target)
    }

    fn selected_model_name(row: Option<&AgentModels>) -> String {
        let Some(row) = row else {
            return String::new();
        };
        for model in &row.models {
            if model.id == row.selected {
                return model.name.clone();
            }
        }
        String::new()
    }

    fn find_agent_modes(&self, target_url: &str) -> Option<&'a AgentModes> {
        if target_url.is_empty() {
            return None;
        }
        let target = target_url.trim_end_matches('/');
        self.0
            .0
            .agent_modes
            .iter()
            .find(|row| row.url.trim_end_matches('/') == target)
    }

    fn selected_mode_name(row: Option<&AgentModes>) -> String {
        let Some(row) = row else {
            return String::new();
        };
        row.modes
            .iter()
            .find(|mode| mode.id == row.selected)
            .map(|mode| mode.name.clone())
            .unwrap_or_else(|| row.selected.clone())
    }

    fn selected_mode_title(row: Option<&AgentModes>) -> String {
        row.and_then(|row| row.modes.iter().find(|mode| mode.id == row.selected))
            .and_then(|mode| mode.description.clone())
            .filter(|description| !description.is_empty())
            .unwrap_or_else(|| translate("composer-permission-change"))
    }
}
