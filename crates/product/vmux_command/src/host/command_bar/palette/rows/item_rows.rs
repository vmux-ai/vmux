use super::mode::{AgentModelsLookup, AgentModesLookup};
use super::{PaletteRow, PaletteRowKind};
use url::form_urlencoded;
use vmux_api::UrlPresentation;
use vmux_api::chat::SlashCommandEntry;
use vmux_api::command_bar::{
    AgentModels, AgentModes, CommandBarCommandEntry, CommandBarOpenEvent, CommandBarPage,
    CommandBarPickRow, CommandBarResultItem, CommandBarTab, CommandPaletteAgent,
    CommandPaletteComposer, HistoryEntry, PaletteGlyph, PaletteMode, PathEntry, SearchEngine,
};
use vmux_api::space::ProjectRow;
use vmux_api::{BuiltinIcon, PageIcon};
use vmux_ui::favicon::FaviconSource;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

impl From<(String, bool)> for PaletteRow {
    fn from((url, is_url): (String, bool)) -> Self {
        let icon = PageIcon::Builtin(if is_url {
            BuiltinIcon::Globe
        } else {
            BuiltinIcon::Search
        });
        let title = if url.is_empty() {
            translate("command-search")
        } else if is_url {
            translate_with(
                "command-open-value",
                &[(
                    "value",
                    TranslationValue::String(UrlPresentation::new(&url).text()),
                )],
            )
        } else {
            translate_with(
                "command-search-value",
                &[("value", TranslationValue::String(&url))],
            )
        };
        let trailing = if url.is_empty() {
            String::new()
        } else {
            "\u{21b5}".to_string()
        };
        Self {
            kind: PaletteRowKind::Navigate,
            display: CommandBarResultItem {
                title,
                url,
                icon,
                trailing,
                ..Default::default()
            },
            is_url,
            ..Default::default()
        }
    }
}

impl PaletteRowKind {
    pub(super) fn glyph(
        navigating: Option<&PaletteRow>,
        mode: &PaletteMode,
        numbered: bool,
    ) -> Option<PaletteGlyph> {
        if matches!(mode, PaletteMode::Picking(_)) && !numbered {
            return None;
        }
        let Some(item) = navigating else {
            return match mode {
                PaletteMode::Command | PaletteMode::Ex | PaletteMode::Slash => {
                    Some(PaletteGlyph::Command)
                }
                PaletteMode::Path => Some(PaletteGlyph::Path),
                PaletteMode::Url => Some(PaletteGlyph::Url),
                PaletteMode::Search => Some(PaletteGlyph::Search),
                PaletteMode::Picking(_) if numbered => Some(PaletteGlyph::Search),
                PaletteMode::Picking(_) => None,
            };
        };
        Some(match item.kind {
            Self::Command | Self::Slash | Self::Pick => PaletteGlyph::Command,
            Self::File | Self::Disabled => PaletteGlyph::Path,
            Self::Stack | Self::History => PaletteGlyph::Url,
            Self::Navigate => {
                if item.is_url {
                    PaletteGlyph::Url
                } else {
                    PaletteGlyph::Search
                }
            }
            Self::Page | Self::Search => PaletteGlyph::Search,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct PaletteComposerInput<'a> {
    pub(super) state: &'a CommandBarOpenEvent,
    pub(super) prompt_targets: &'a [PaletteRow],
    pub(super) target: Option<&'a PaletteRow>,
}

impl From<&PaletteRow> for CommandPaletteAgent {
    fn from(item: &PaletteRow) -> Self {
        Self {
            url: item.display.url.clone(),
            title: item.page_title.clone(),
            icon: item.page_icon.clone(),
            is_local: item.page_is_local,
            health: item.page_health,
            detail: item.page_detail.clone(),
        }
    }
}

impl From<PaletteComposerInput<'_>> for CommandPaletteComposer {
    fn from(input: PaletteComposerInput<'_>) -> Self {
        let (state, prompt_targets, target) = (input.state, input.prompt_targets, input.target);
        let context = &state.prompt_context;
        let agent_url = target
            .and_then(PaletteRow::prompt_target_url)
            .unwrap_or_default()
            .to_string();
        let agent_title = target
            .filter(|row| row.kind == PaletteRowKind::Page)
            .map_or_else(|| "Agent".to_string(), |row| row.page_title.clone());
        let agents = prompt_targets
            .iter()
            .filter(|item| item.kind == PaletteRowKind::Page)
            .map(CommandPaletteAgent::from)
            .collect();
        let models = Option::<&AgentModels>::from(AgentModelsLookup(state, &agent_url));
        let modes = Option::<&AgentModes>::from(AgentModesLookup(state, &agent_url));
        let mode = modes.and_then(|r| r.modes.iter().find(|m| m.id == r.selected));
        let model_name = models
            .and_then(|r| r.models.iter().find(|m| m.id == r.selected))
            .map(|m| m.name.clone())
            .unwrap_or_default();
        let permission_name = mode
            .map(|m| m.name.clone())
            .unwrap_or_else(|| modes.map(|r| r.selected.clone()).unwrap_or_default());
        let permission_title = mode
            .and_then(|m| m.description.as_deref())
            .filter(|d| !d.is_empty())
            .map_or_else(|| translate("composer-permission-change"), str::to_string);
        let project_row = ProjectRow::for_directory(&context.projects, &context.cwd)
            .or_else(|| context.projects.iter().find(|p| p.is_active));
        let workspace_label = project_row
            .map(|p| p.label.clone())
            .or_else(|| {
                (!context.workspace_name.is_empty()).then(|| context.workspace_name.clone())
            })
            .unwrap_or_else(|| translate("agent-project-select"));
        let path = project_row
            .map(|p| p.path.as_str())
            .filter(|p| !p.is_empty())
            .unwrap_or(&context.cwd);
        let choose = translate("agent-project-choose");
        let workspace_title = if path.is_empty() {
            choose
        } else {
            format!("{choose} \u{00b7} {path}")
        };
        let (branch_label, branch_title) = if context.branch.is_empty() {
            ("Git".to_string(), translate("composer-git-repository"))
        } else {
            let args = [("branch", TranslationValue::String(&context.branch))];
            (
                context.branch.clone(),
                translate_with("composer-branch-name", &args),
            )
        };
        let worktree_title = if context.base_ref.is_empty() {
            "Linked worktree".to_string()
        } else {
            format!("Worktree from {}", context.base_ref)
        };
        Self {
            loading: state.pages.is_empty() && state.commands.is_empty(),
            agents,
            agent_title,
            agent_url,
            model_name,
            model_options: models.map(|r| r.models.clone()).unwrap_or_default(),
            model_agent_key: models.map(|r| r.agent_key.clone()).unwrap_or_default(),
            model_current_id: models.map(|r| r.selected.clone()).unwrap_or_default(),
            permission_modes: modes.map(|r| r.modes.clone()).unwrap_or_default(),
            permission_agent_key: modes.map(|r| r.agent_key.clone()).unwrap_or_default(),
            permission_current_id: modes.map(|r| r.selected.clone()).unwrap_or_default(),
            permission_name,
            permission_title,
            workspace_label,
            workspace_title,
            branch_label,
            branch_title,
            worktree_title,
            project: path.to_string(),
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

impl From<&CommandBarPickRow> for PaletteRow {
    fn from(row: &CommandBarPickRow) -> Self {
        let display = CommandBarResultItem {
            title: row.label.clone(),
            trailing: "\u{21b5}".to_string(),
            ..Default::default()
        };
        Self {
            kind: PaletteRowKind::Pick,
            display,
            pick: Some(row.pick.clone()),
            ..Default::default()
        }
    }
}

impl From<(&CommandBarTab, PageIcon)> for PaletteRow {
    fn from((tab, icon): (&CommandBarTab, PageIcon)) -> Self {
        let trailing = if tab.location.is_empty() {
            translate("command-stack")
        } else {
            tab.location.clone()
        };
        let display = CommandBarResultItem {
            title: tab.title.clone(),
            subtitle: tab.url.clone(),
            url: tab.url.clone(),
            icon,
            trailing,
            ..Default::default()
        };
        Self {
            kind: PaletteRowKind::Stack,
            display,
            tab: Some((tab.pane_id, tab.tab_index as usize)),
            ..Default::default()
        }
    }
}

impl From<&CommandBarCommandEntry> for PaletteRow {
    fn from(command: &CommandBarCommandEntry) -> Self {
        let display = CommandBarResultItem {
            leading: ">_".to_string(),
            title: command.name.clone(),
            trailing: command.shortcut.clone(),
            ..Default::default()
        };
        Self {
            kind: PaletteRowKind::Command,
            display,
            command_id: command.id.clone(),
            command_name: command.name.clone(),
            ..Default::default()
        }
    }
}

impl From<(&CommandBarPage, bool)> for PaletteRow {
    fn from((page, prompt_target): (&CommandBarPage, bool)) -> Self {
        let trailing = if page.shortcut.is_empty() {
            translate("command-new-tab")
        } else {
            page.shortcut.clone()
        };
        let display = CommandBarResultItem {
            title: page.title.clone(),
            subtitle: page.url.clone(),
            url: page.url.clone(),
            icon: page.icon.clone(),
            trailing,
            ..Default::default()
        };
        Self {
            kind: PaletteRowKind::Page,
            display,
            page_title: page.title.clone(),
            page_icon: page.icon.clone(),
            page_shortcut: page.shortcut.clone(),
            page_is_local: page.is_local,
            page_health: page.health,
            page_detail: page.detail.clone(),
            prompt_target,
            prompt_hint: false,
            ..Default::default()
        }
    }
}

impl From<&PathEntry> for PaletteRow {
    fn from(entry: &PathEntry) -> Self {
        let title = entry
            .full_path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(&entry.full_path)
            .to_string();
        let shown = if entry.project.is_empty() {
            entry.full_path.as_str()
        } else {
            entry.name.as_str()
        };
        let subtitle = shown
            .trim_end_matches('/')
            .rsplit_once('/')
            .map(|(dir, _)| dir.to_string())
            .unwrap_or_default();
        let trailing = if entry.is_dir {
            String::new()
        } else {
            "\u{21b5}".to_string()
        };
        let display = CommandBarResultItem {
            title,
            subtitle,
            badge: entry.project.clone(),
            file_path: entry.full_path.clone(),
            directory: entry.is_dir,
            trailing,
            ..Default::default()
        };
        Self {
            kind: PaletteRowKind::File,
            display,
            ..Default::default()
        }
    }
}

impl From<&SlashCommandEntry> for PaletteRow {
    fn from(command: &SlashCommandEntry) -> Self {
        let name = command.command.name().to_string();
        let display = CommandBarResultItem {
            leading: "/".to_string(),
            title: name.clone(),
            subtitle: command.description.clone(),
            trailing: "\u{21b5}".to_string(),
            ..Default::default()
        };
        Self {
            kind: PaletteRowKind::Slash,
            display,
            slash_name: name,
            ..Default::default()
        }
    }
}

impl From<(&SearchEngine, &str)> for PaletteRow {
    fn from((engine, query): (&SearchEngine, &str)) -> Self {
        let encoded: String = form_urlencoded::byte_serialize(query.trim().as_bytes()).collect();
        let url = engine.query_url.replace("{query}", &encoded);
        let favicon_url = FaviconSource::resolve("", &url, "vmux").unwrap_or_default();
        let display = CommandBarResultItem {
            title: format!("Search with {}", engine.name),
            url,
            icon: PageIcon::Builtin(BuiltinIcon::Globe),
            favicon_url,
            trailing: "\u{21b5}".to_string(),
            ..Default::default()
        };
        Self {
            kind: PaletteRowKind::Search,
            display,
            search_query: query.to_string(),
            ..Default::default()
        }
    }
}

impl From<&HistoryEntry> for PaletteRow {
    fn from(entry: &HistoryEntry) -> Self {
        let title = if entry.title.is_empty() {
            entry.url.clone()
        } else {
            entry.title.clone()
        };
        let display = CommandBarResultItem {
            title,
            subtitle: entry.url.clone(),
            url: entry.url.clone(),
            favicon_url: entry.favicon_url.clone(),
            ..Default::default()
        };
        Self {
            kind: PaletteRowKind::History,
            display,
            ..Default::default()
        }
    }
}
