use super::files::PaletteMergedRows;
use super::item_rows::PaletteItemRows;
use super::mode::PaletteDraftRules;
use super::nav_rows::PaletteNavRows;
use super::{PaletteRow, PaletteRowActivation, PaletteRowKind, PaletteRowsSnapshot};
use vmux_api::command_bar::{CommandBarPage, SearchEngine};
use vmux_path::NavigationText;

pub(super) struct PalettePromptRows<'a>(#[allow(dead_code)] &'a PaletteRowsSnapshot);

impl PalettePromptRows<'_> {
    pub(super) fn prepend_targets(
        results: &mut Vec<PaletteRow>,
        selected_target: Option<&PaletteRow>,
        recent_targets: &[PaletteRow],
        query: &str,
    ) {
        if !PaletteDraftRules::is_prompt(query)
            || results
                .iter()
                .any(|item| PaletteRowActivation::prompt_target_url(item).is_some())
        {
            return;
        }
        let mut suggestions = Vec::new();
        for target in selected_target.into_iter().chain(recent_targets) {
            let Some(url) = PaletteRowActivation::prompt_target_url(target) else {
                continue;
            };
            if suggestions
                .iter()
                .any(|existing| PaletteRowActivation::prompt_target_url(existing) == Some(url))
            {
                continue;
            }
            suggestions.push(target.clone());
            if suggestions.len() == 3 {
                break;
            }
        }
        let mut leading = Vec::new();
        let mut rest = Vec::new();
        for target in suggestions {
            if leading.is_empty() {
                leading.push(target);
            } else {
                rest.push(target);
            }
        }
        let mut after = leading.len();
        results.splice(0..0, leading);
        for (index, item) in results.iter().enumerate() {
            if item.kind == PaletteRowKind::File {
                after = index + 1;
            }
        }
        let tail = results.split_off(after);
        results.extend(rest);
        results.extend(tail);
    }

    pub(super) fn prompt_rows(
        pages: &[CommandBarPage],
        search_engines: &[SearchEngine],
        query: &str,
    ) -> Vec<PaletteRow> {
        let search_lower = query.trim().to_lowercase();
        let mut results = Vec::new();
        for target in PaletteMergedRows::prompt_targets(pages, query) {
            if PaletteRowActivation::prompt_target_matches(&target, query) {
                results.push(target);
            }
        }
        let trimmed = query.trim();
        if PaletteDraftRules::is_prompt(trimmed) {
            for engine in search_engines.iter().take(3) {
                results.push(PaletteNavRows::search_row(engine, trimmed));
            }
        }
        let mut app_pages: Vec<&CommandBarPage> = pages
            .iter()
            .filter(|page| !page.prompt_target && !page.startup)
            .filter(|page| PaletteMergedRows::page_matches(page, &search_lower))
            .collect();
        app_pages.sort_by_cached_key(|page| page.url.to_lowercase());
        for page in app_pages {
            results.push(PaletteItemRows::page_row(page, false));
        }
        if !PaletteDraftRules::is_prompt(trimmed) && !trimmed.is_empty() {
            results.push(PaletteNavRows::navigate_row(
                trimmed.to_string(),
                NavigationText::new(trimmed).looks_like_url(),
            ));
        }
        results
    }
}
