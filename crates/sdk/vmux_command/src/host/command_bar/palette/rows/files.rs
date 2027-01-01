use super::mode::PaletteQuery;
use super::{PaletteRow, PaletteRowKind};
use std::path::PathBuf;
use vmux_api::PageIcon;
use vmux_api::command_bar::{CommandBarPage, CommandBarResultItem, PathEntry};
use vmux_i18n::{TranslationValue, translate, translate_with};
use vmux_path::{NavigationAnalysis, NavigationText};

pub(super) struct PageMatch<'a>(pub(super) &'a CommandBarPage, pub(super) &'a str);

impl From<PageMatch<'_>> for bool {
    fn from(PageMatch(page, search_lower): PageMatch<'_>) -> Self {
        search_lower.is_empty()
            || page.title.to_lowercase().contains(search_lower)
            || page.url.to_lowercase().contains(search_lower)
            || page
                .keywords
                .iter()
                .any(|keyword| keyword.to_lowercase().contains(search_lower))
    }
}

pub(super) struct MatchingPageRows<'a>(pub(super) &'a [CommandBarPage], pub(super) &'a str);

impl From<MatchingPageRows<'_>> for Vec<PaletteRow> {
    fn from(MatchingPageRows(pages, search_lower): MatchingPageRows<'_>) -> Self {
        let mut matched: Vec<&CommandBarPage> = pages
            .iter()
            .filter(|page| bool::from(PageMatch(page, search_lower)))
            .collect();
        matched.sort_by_key(|page| page.url.to_lowercase());
        matched
            .into_iter()
            .map(|page| PaletteRow::from((page, false)))
            .collect()
    }
}

pub(super) struct StackIconLookup<'a>(pub(super) &'a [CommandBarPage], pub(super) &'a str);

impl From<StackIconLookup<'_>> for PageIcon {
    fn from(StackIconLookup(pages, url): StackIconLookup<'_>) -> Self {
        let trimmed = url.trim_end_matches('/');
        pages
            .iter()
            .find(|page| page.url == url || page.url.trim_end_matches('/') == trimmed)
            .map(|page| page.icon.clone())
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy)]
pub(super) struct PalettePages<'a>(pub(super) &'a [CommandBarPage], pub(super) &'a str);

impl From<PalettePages<'_>> for Vec<PaletteRow> {
    fn from(PalettePages(pages, query): PalettePages<'_>) -> Self {
        let search_lower = query.trim().to_lowercase();
        let targets: Vec<&CommandBarPage> =
            pages.iter().filter(|page| page.prompt_target).collect();
        let matches: Vec<&CommandBarPage> = targets
            .iter()
            .copied()
            .filter(|page| bool::from(PageMatch(page, &search_lower)))
            .collect();
        let visible = if matches.is_empty() { targets } else { matches };
        visible
            .into_iter()
            .map(|page| PaletteRow::from((page, true)))
            .collect()
    }
}

struct FileNameQuery<'a>(&'a str);

impl From<FileNameQuery<'_>> for bool {
    fn from(query: FileNameQuery<'_>) -> Self {
        for term in query.0.split_whitespace() {
            if term.contains('/') {
                return true;
            }
            let Some((stem, extension)) = term.rsplit_once('.') else {
                continue;
            };
            if stem.is_empty() || extension.is_empty() || extension.len() > 5 {
                continue;
            }
            if extension.chars().all(|ch| ch.is_ascii_alphanumeric()) {
                return true;
            }
        }
        false
    }
}

pub(super) struct FileCompletionMerge<'a> {
    pub(super) entries: &'a [PathEntry],
    pub(super) query: &'a str,
    pub(super) partial: bool,
    pub(super) total: usize,
    pub(super) matched: Vec<PaletteRow>,
}

impl From<FileCompletionMerge<'_>> for Vec<PaletteRow> {
    fn from(input: FileCompletionMerge<'_>) -> Self {
        if Option::<String>::from(PaletteQuery(input.query)).is_none() {
            return input.matched;
        }
        if input.entries.is_empty() && !input.partial {
            return input.matched;
        }
        let trimmed = input.query.trim();
        let leads = NavigationAnalysis::from(NavigationText(trimmed)).looks_like_path
            || bool::from(FileNameQuery(trimmed));
        let mut files = Vec::with_capacity(input.entries.len());
        let mut listed = Vec::with_capacity(input.entries.len());
        for entry in input.entries {
            files.push(PaletteRow::from(entry));
            listed.push(entry.full_path.as_str());
        }
        let mut rest = Vec::with_capacity(input.matched.len());
        for item in input.matched {
            let duplicate = item.kind == PaletteRowKind::History
                && vmux_path::FileUrl::try_from(&item.display.url)
                    .and_then(PathBuf::try_from)
                    .ok()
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
        if input.partial {
            merged.push(PaletteRow {
                kind: PaletteRowKind::Disabled,
                display: CommandBarResultItem {
                    leading: "!".to_string(),
                    title: translate("command-partial-index"),
                    disabled: true,
                    ..Default::default()
                },
                ..Default::default()
            });
        }
        if input.total > input.entries.len() {
            merged.push(PaletteRow {
                kind: PaletteRowKind::Disabled,
                display: CommandBarResultItem {
                    leading: "+".to_string(),
                    title: translate_with(
                        "command-more-matches",
                        &[
                            (
                                "shown",
                                TranslationValue::Number(input.entries.len() as i64),
                            ),
                            ("total", TranslationValue::Number(input.total as i64)),
                        ],
                    ),
                    disabled: true,
                    ..Default::default()
                },
                ..Default::default()
            });
        }
        merged
    }
}

#[cfg(test)]
#[derive(Clone, Copy)]
pub(super) struct PaletteFileCompletions<'a>(pub(super) &'a [PathEntry]);

#[cfg(test)]
impl PaletteFileCompletions<'_> {
    pub(super) fn merge_rows(
        self,
        query: &str,
        partial: bool,
        total: usize,
        matched: Vec<PaletteRow>,
    ) -> Vec<PaletteRow> {
        Vec::from(FileCompletionMerge {
            entries: self.0,
            query,
            partial,
            total,
            matched,
        })
    }
}
