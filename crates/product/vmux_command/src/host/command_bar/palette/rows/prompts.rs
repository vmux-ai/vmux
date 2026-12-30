use super::files::{PageMatch, PalettePages};
use super::mode::PaletteQuery;
use super::{PaletteRow, PaletteRowKind};
use vmux_api::command_bar::{CommandBarPage, SearchEngine};
use vmux_path::NavigationText;

#[derive(Clone, Copy)]
pub(super) struct PalettePromptInput<'a> {
    pub(super) pages: &'a [CommandBarPage],
    pub(super) search_engines: &'a [SearchEngine],
}

impl PalettePromptInput<'_> {
    pub(super) fn prepend_targets(
        results: &mut Vec<PaletteRow>,
        selected_target: Option<&PaletteRow>,
        recent_targets: &[PaletteRow],
        query: &str,
    ) {
        if !PaletteQuery(query).is_prompt()
            || results
                .iter()
                .any(|item| item.prompt_target_url().is_some())
        {
            return;
        }
        let mut suggestions = Vec::new();
        for target in selected_target.into_iter().chain(recent_targets) {
            let Some(url) = target.prompt_target_url() else {
                continue;
            };
            if suggestions
                .iter()
                .any(|existing: &PaletteRow| existing.prompt_target_url() == Some(url))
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
}

pub(super) struct PromptRowsQuery<'a> {
    pub(super) input: PalettePromptInput<'a>,
    pub(super) query: &'a str,
}

impl From<PromptRowsQuery<'_>> for Vec<PaletteRow> {
    fn from(PromptRowsQuery { input, query }: PromptRowsQuery<'_>) -> Self {
        let search_lower = query.trim().to_lowercase();
        let mut results = Vec::new();
        for target in PalettePages(input.pages).prompt_targets(query) {
            if target.prompt_target_matches(query) {
                results.push(target);
            }
        }
        let trimmed = query.trim();
        if PaletteQuery(trimmed).is_prompt() {
            for engine in input.search_engines.iter().take(3) {
                results.push(PaletteRow::from((engine, trimmed)));
            }
        }
        let mut app_pages: Vec<&CommandBarPage> = input
            .pages
            .iter()
            .filter(|page| !page.prompt_target && !page.startup)
            .filter(|page| bool::from(PageMatch(page, &search_lower)))
            .collect();
        app_pages.sort_by_cached_key(|page| page.url.to_lowercase());
        for page in app_pages {
            results.push(PaletteRow::from((page, false)));
        }
        if !PaletteQuery(trimmed).is_prompt() && !trimmed.is_empty() {
            results.push(PaletteRow::navigate(
                trimmed.to_string(),
                NavigationText::new(trimmed).looks_like_url(),
            ));
        }
        results
    }
}
