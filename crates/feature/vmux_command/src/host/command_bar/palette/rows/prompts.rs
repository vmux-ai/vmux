use super::super::PaletteDraftInput;
use super::{PaletteRow, PaletteRowKind, PaletteRowsSnapshot};
use vmux_api::command_bar::{CommandBarPage, SearchEngine};
use vmux_path::NavigationText;

impl PaletteRowsSnapshot {
    pub(super) fn prepend_targets(
        results: &mut Vec<PaletteRow>,
        selected_target: Option<&PaletteRow>,
        recent_targets: &[PaletteRow],
        query: &str,
    ) {
        if !PaletteDraftInput::is_prompt(query)
            || results
                .iter()
                .any(|item| Self::prompt_target_url(item).is_some())
        {
            return;
        }
        let mut suggestions = Vec::new();
        for target in selected_target.into_iter().chain(recent_targets) {
            let Some(url) = Self::prompt_target_url(target) else {
                continue;
            };
            if suggestions
                .iter()
                .any(|existing| Self::prompt_target_url(existing) == Some(url))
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
        for target in Self::prompt_targets(pages, query) {
            if Self::prompt_target_matches(&target, query) {
                results.push(target);
            }
        }
        let trimmed = query.trim();
        if PaletteDraftInput::is_prompt(trimmed) {
            for engine in search_engines.iter().take(3) {
                results.push(Self::search_row(engine, trimmed));
            }
        }
        let mut app_pages: Vec<&CommandBarPage> = pages
            .iter()
            .filter(|page| !page.prompt_target && !page.startup)
            .filter(|page| Self::page_matches(page, &search_lower))
            .collect();
        app_pages.sort_by_cached_key(|page| page.url.to_lowercase());
        for page in app_pages {
            results.push(Self::page_row(page, false));
        }
        if !PaletteDraftInput::is_prompt(trimmed) && !trimmed.is_empty() {
            results.push(Self::navigate_row(
                trimmed.to_string(),
                NavigationText::new(trimmed).looks_like_url(),
            ));
        }
        results
    }
}
