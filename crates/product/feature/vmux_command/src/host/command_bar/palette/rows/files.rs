use super::file_rows::PaletteFileRows;
use super::item_rows::PaletteItemRows;
use super::mode::PaletteDraftRules;
use super::nav_rows::PaletteNavRows;
use super::{PaletteRow, PaletteRowKind, PaletteRowsSnapshot};
use vmux_api::command_bar::{CommandBarPage, PathEntry};
use vmux_path::NavigationText;

pub(super) struct PaletteMergedRows<'a>(#[allow(dead_code)] &'a PaletteRowsSnapshot);

impl PaletteMergedRows<'_> {
    pub(super) fn merge_file_rows(
        query: &str,
        entries: &[PathEntry],
        partial: bool,
        total: usize,
        matched: Vec<PaletteRow>,
    ) -> Vec<PaletteRow> {
        if PaletteDraftRules::parse_completion_query(query).is_none() {
            return matched;
        }
        if entries.is_empty() && !partial {
            return matched;
        }
        let trimmed = query.trim();
        let leads = NavigationText::new(trimmed).looks_like_path()
            || PaletteDraftRules::names_a_file(trimmed);
        let mut files = Vec::with_capacity(entries.len());
        let mut listed = Vec::with_capacity(entries.len());
        for entry in entries {
            files.push(PaletteFileRows::file_row(entry));
            listed.push(entry.full_path.as_str());
        }
        let mut rest = Vec::with_capacity(matched.len());
        for item in matched {
            let duplicate = item.kind == PaletteRowKind::History
                && vmux_path::FileUrl::parse(&item.display.url)
                    .and_then(|url| url.path())
                    .is_some_and(|path| listed.contains(&path.to_string_lossy().as_ref()));
            if !duplicate {
                rest.push(item);
            }
        }
        let mut merged = if leads {
            files.extend(rest);
            files
        } else {
            let mut ahead = Vec::with_capacity(rest.len());
            let mut fallbacks = Vec::new();
            for item in rest {
                if item.kind == PaletteRowKind::Search {
                    fallbacks.push(item);
                } else {
                    ahead.push(item);
                }
            }
            ahead.extend(files);
            ahead.extend(fallbacks);
            ahead
        };
        if partial {
            merged.push(PaletteNavRows::partial_index_row());
        }
        if total > entries.len() {
            merged.push(PaletteFileRows::more_matches_row(entries.len(), total));
        }
        merged
    }

    pub(super) fn page_matches(page: &CommandBarPage, search_lower: &str) -> bool {
        search_lower.is_empty()
            || page.title.to_lowercase().contains(search_lower)
            || page.url.to_lowercase().contains(search_lower)
            || page
                .keywords
                .iter()
                .any(|keyword| keyword.to_lowercase().contains(search_lower))
    }

    pub(super) fn page_results(pages: &[CommandBarPage], search_lower: &str) -> Vec<PaletteRow> {
        let mut matched: Vec<&CommandBarPage> = pages
            .iter()
            .filter(|page| Self::page_matches(page, search_lower))
            .collect();
        matched.sort_by_key(|page| page.url.to_lowercase());
        matched
            .into_iter()
            .map(|page| PaletteItemRows::page_row(page, false))
            .collect()
    }

    pub(super) fn prompt_targets(pages: &[CommandBarPage], query: &str) -> Vec<PaletteRow> {
        let search_lower = query.trim().to_lowercase();
        let targets: Vec<&CommandBarPage> =
            pages.iter().filter(|page| page.prompt_target).collect();
        let matches: Vec<&CommandBarPage> = targets
            .iter()
            .copied()
            .filter(|page| Self::page_matches(page, &search_lower))
            .collect();
        let visible = if matches.is_empty() { targets } else { matches };
        visible
            .into_iter()
            .map(|page| PaletteItemRows::page_row(page, true))
            .collect()
    }
}
