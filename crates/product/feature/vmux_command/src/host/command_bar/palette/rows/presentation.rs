use super::{PaletteRow, PaletteRowActivation, PaletteRowKind, PaletteRowsSnapshot};
use vmux_api::command_bar::{CommandBarPage, CommandPaletteComposer, PaletteGlyph, PaletteMode};
use vmux_api::{PageIcon, VmuxRoute};

pub(super) struct PaletteRowPresentation<'a>(#[allow(dead_code)] &'a PaletteRowsSnapshot);

impl PaletteRowPresentation<'_> {
    pub(super) fn insert_target(
        results: &mut Vec<PaletteRow>,
        selected_target: Option<&PaletteRow>,
        query: &str,
    ) {
        let Some(target) = selected_target else {
            return;
        };
        if PaletteRowActivation::prompt_target_matches(target, query) {
            return;
        }
        let at = results
            .iter()
            .position(|item| matches!(item.kind, PaletteRowKind::Navigate | PaletteRowKind::Search))
            .unwrap_or(results.len());
        results.insert(at, target.clone());
    }

    pub(super) fn stack_icon_for(pages: &[CommandBarPage], url: &str) -> PageIcon {
        let trimmed = url.trim_end_matches('/');
        pages
            .iter()
            .find(|page| page.url == url || page.url.trim_end_matches('/') == trimmed)
            .map(|page| page.icon.clone())
            .unwrap_or_default()
    }

    pub(super) fn glyph_for(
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
        let glyph = match item.kind {
            PaletteRowKind::Command | PaletteRowKind::Slash | PaletteRowKind::Pick => {
                PaletteGlyph::Command
            }
            PaletteRowKind::File | PaletteRowKind::Disabled => PaletteGlyph::Path,
            PaletteRowKind::Stack | PaletteRowKind::History => PaletteGlyph::Url,
            PaletteRowKind::Navigate => {
                if item.is_url {
                    PaletteGlyph::Url
                } else {
                    PaletteGlyph::Search
                }
            }
            PaletteRowKind::Page | PaletteRowKind::Search => PaletteGlyph::Search,
        };
        Some(glyph)
    }

    pub(super) fn row_text_over(item: Option<&PaletteRow>, query: &str) -> Option<String> {
        let item = item?;
        if item.kind == PaletteRowKind::File {
            return None;
        }
        let text = match item.kind {
            PaletteRowKind::Command => format!("> {}", item.command_name),
            PaletteRowKind::Slash => format!("/{} ", item.slash_name),
            PaletteRowKind::Pick => item.display.title.clone(),
            PaletteRowKind::Navigate | PaletteRowKind::Stack => item.display.url.clone(),
            PaletteRowKind::Search => item.search_query.clone(),
            PaletteRowKind::Page => item.page_title.clone(),
            PaletteRowKind::History => item.display.title.clone(),
            PaletteRowKind::File => item.display.file_path.clone(),
            PaletteRowKind::Disabled => query.to_string(),
        };
        if text == query { None } else { Some(text) }
    }

    pub(super) fn accent_agent(composer: &CommandPaletteComposer) -> Option<String> {
        if !composer.model_agent_key.is_empty() {
            return Some(composer.model_agent_key.clone());
        }
        if !composer.permission_agent_key.is_empty() {
            return Some(composer.permission_agent_key.clone());
        }
        let route = VmuxRoute::parse(&composer.agent_url)?;
        url::form_urlencoded::parse(route.query()?.as_bytes()).find_map(|(key, value)| {
            (key == "agent" && !value.is_empty()).then(|| value.into_owned())
        })
    }
}
