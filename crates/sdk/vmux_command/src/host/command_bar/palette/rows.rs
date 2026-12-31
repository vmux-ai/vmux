use super::{PaletteDraftInput, PaletteOpen, PaletteSnapshot};
use crate::CommandPaletteSurface;
use bevy_ecs::prelude::Component;
use collect::PaletteRowRequest;
use files::PalettePages;
use item_rows::PaletteComposerInput;
use mode::{OpenSpecModeFn, OpenSpecPlaceholderFn, PaletteOpenSpec};
pub(crate) use mode::{PaletteQuery, QueryOpensAtEndFn, QueryOpensTypedUrlFn};
use prompts::{PalettePromptInput, PrependTargetsFn};
use url::form_urlencoded;
use vmux_api::command_bar::{
    CommandBarOpenEvent, CommandBarPick, CommandBarResultItem, CommandPaletteComposer,
    CommandPaletteProjection, PaletteGlyph, PaletteMode, ProviderHealth,
};
use vmux_api::{PageIcon, VmuxRoute};
use vmux_i18n::translate;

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

impl<'a> From<&'a PaletteRow> for Option<&'a str> {
    fn from(row: &'a PaletteRow) -> Self {
        (row.kind == PaletteRowKind::Page && row.prompt_target).then_some(row.display.url.as_str())
    }
}

pub(super) type PromptTargetMatchesFn<'a> = Box<dyn FnOnce(&str) -> bool + 'a>;

impl<'a> From<&'a PaletteRow> for PromptTargetMatchesFn<'a> {
    fn from(row: &'a PaletteRow) -> Self {
        Box::new(move |query| {
            if row.kind != PaletteRowKind::Page || !row.prompt_target {
                return false;
            }
            let search_lower = query.trim().to_lowercase();
            !search_lower.is_empty()
                && (row.page_title.to_lowercase().contains(&search_lower)
                    || row.display.url.to_lowercase().contains(&search_lower))
        })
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

impl From<(&PaletteOpen, &PaletteDraftInput, &PaletteSnapshot, &str)> for PaletteRowsSnapshot {
    fn from(
        (opened, draft, snapshot, query): (
            &PaletteOpen,
            &PaletteDraftInput,
            &PaletteSnapshot,
            &str,
        ),
    ) -> Self {
        let state = &opened.0;
        let is_start = draft.surface == CommandPaletteSurface::Start;
        let mode = OpenSpecModeFn::from(PaletteOpenSpec(state))(query);
        let prompt_targets = Vec::<PaletteRow>::from(PalettePages(&state.pages, ""));
        let offline_only = state.prompt_context.offline_only;
        let default_target = prompt_targets
            .iter()
            .find(|item| {
                (!offline_only || item.page_is_local)
                    && Option::<&str>::from(*item) == Some(draft.target_url.as_str())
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
        let prompt_mode = matches!(mode, PaletteMode::Search) && bool::from(PaletteQuery(query));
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
            PrependTargetsFn::from(PalettePromptInput {
                pages: &state.pages,
                search_engines: &state.search_engines,
            })(&mut items, default_target.as_ref(), &visible_targets, query);
        } else if prompt_mode
            && let Some(target) = default_target.as_ref()
            && !PromptTargetMatchesFn::from(target)(query)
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
                && Option::<&str>::from(&*item).is_some()
                && !PromptTargetMatchesFn::from(&*item)(query);
            if item.kind == PaletteRowKind::Page && item.prompt_hint != show_hint {
                item.prompt_hint = show_hint;
                if show_hint {
                    item.display.title = format!("Ask {}", item.page_title);
                    item.display.subtitle.clear();
                    item.display.trailing = translate("command-prompt");
                } else {
                    item.display.title.clone_from(&item.page_title);
                    item.display.subtitle.clone_from(&item.display.url);
                    item.display.trailing = if item.page_shortcut.is_empty() {
                        translate("command-new-tab")
                    } else {
                        item.page_shortcut.clone()
                    };
                }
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

impl From<&PaletteRow> for PaletteGlyph {
    fn from(item: &PaletteRow) -> Self {
        match item.kind {
            PaletteRowKind::Command | PaletteRowKind::Slash | PaletteRowKind::Pick => Self::Command,
            PaletteRowKind::File | PaletteRowKind::Disabled => Self::Path,
            PaletteRowKind::Stack | PaletteRowKind::History => Self::Url,
            PaletteRowKind::Navigate if item.is_url => Self::Url,
            PaletteRowKind::Navigate | PaletteRowKind::Page | PaletteRowKind::Search => {
                Self::Search
            }
        }
    }
}

impl From<PaletteProjectionInput<'_>> for (CommandPaletteProjection, CommandPaletteComposer) {
    fn from(input: PaletteProjectionInput<'_>) -> Self {
        let selected = input.selected.min(input.items.len().saturating_sub(1));
        let active = input.items.get(selected);
        let navigating = if input.navigating { active } else { None };
        let effective_target = input
            .items
            .get(selected)
            .filter(|item| Option::<&str>::from(*item).is_some())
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
            VmuxRoute::try_from(composer.agent_url.as_str())
                .ok()
                .and_then(|route| {
                    form_urlencoded::parse(route.as_ref().query()?.as_bytes()).find_map(
                        |(key, value)| {
                            (key == "agent" && !value.is_empty()).then(|| value.into_owned())
                        },
                    )
                })
        };
        let row_text = if input.start_prompt_mode {
            None
        } else {
            navigating.and_then(|item| {
                let text = match item.kind {
                    PaletteRowKind::File => return None,
                    PaletteRowKind::Command => format!("> {}", item.command_name),
                    PaletteRowKind::Slash => format!("/{} ", item.slash_name),
                    PaletteRowKind::Pick | PaletteRowKind::History => item.display.title.clone(),
                    PaletteRowKind::Navigate | PaletteRowKind::Stack => item.display.url.clone(),
                    PaletteRowKind::Search => item.search_query.clone(),
                    PaletteRowKind::Page => item.page_title.clone(),
                    PaletteRowKind::Disabled => input.query.to_string(),
                };
                (text != input.query).then_some(text)
            })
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
        let glyph = if matches!(input.mode, PaletteMode::Picking(_)) && !input.numbered {
            None
        } else if let Some(item) = navigating {
            Some(PaletteGlyph::from(item))
        } else {
            match input.mode {
                PaletteMode::Command | PaletteMode::Ex | PaletteMode::Slash => {
                    Some(PaletteGlyph::Command)
                }
                PaletteMode::Path => Some(PaletteGlyph::Path),
                PaletteMode::Url => Some(PaletteGlyph::Url),
                PaletteMode::Search => Some(PaletteGlyph::Search),
                PaletteMode::Picking(_) if input.numbered => Some(PaletteGlyph::Search),
                PaletteMode::Picking(_) => None,
            }
        };
        let projection = CommandPaletteProjection {
            query: input.query.to_string(),
            rows,
            selected: selected as u32,
            navigating: input.navigating,
            row_text,
            placeholder: OpenSpecPlaceholderFn::from(PaletteOpenSpec(input.state))(
                input.mode,
                input.surface,
            ),
            glyph,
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
