use super::mode::PaletteQuery;
use super::{PaletteRow, PaletteRowKind};
use vmux_api::PageIcon;
use vmux_api::command_bar::{CommandBarPage, CommandBarResultItem, PathEntry};
use vmux_path::NavigationText;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

#[derive(Clone, Copy)]
pub(super) struct PalettePages<'a>(pub(super) &'a [CommandBarPage]);

impl PalettePages<'_> {
    pub(super) fn page_matches(page: &CommandBarPage, search_lower: &str) -> bool {
        search_lower.is_empty()
            || page.title.to_lowercase().contains(search_lower)
            || page.url.to_lowercase().contains(search_lower)
            || page
                .keywords
                .iter()
                .any(|keyword| keyword.to_lowercase().contains(search_lower))
    }

    pub(super) fn results(self, search_lower: &str) -> Vec<PaletteRow> {
        let mut matched: Vec<&CommandBarPage> = self
            .0
            .iter()
            .filter(|page| Self::page_matches(page, search_lower))
            .collect();
        matched.sort_by_key(|page| page.url.to_lowercase());
        matched
            .into_iter()
            .map(|page| PaletteRow::from((page, false)))
            .collect()
    }

    pub(super) fn prompt_targets(self, query: &str) -> Vec<PaletteRow> {
        let search_lower = query.trim().to_lowercase();
        let targets: Vec<&CommandBarPage> =
            self.0.iter().filter(|page| page.prompt_target).collect();
        let matches: Vec<&CommandBarPage> = targets
            .iter()
            .copied()
            .filter(|page| Self::page_matches(page, &search_lower))
            .collect();
        let visible = if matches.is_empty() { targets } else { matches };
        visible
            .into_iter()
            .map(|page| PaletteRow::from((page, true)))
            .collect()
    }

    pub(super) fn stack_icon_for(self, url: &str) -> PageIcon {
        let trimmed = url.trim_end_matches('/');
        self.0
            .iter()
            .find(|page| page.url == url || page.url.trim_end_matches('/') == trimmed)
            .map(|page| page.icon.clone())
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy)]
pub(super) struct PaletteFileCompletions<'a>(pub(super) &'a [PathEntry]);

impl PaletteFileCompletions<'_> {
    pub(super) fn merge_rows(
        self,
        query: &str,
        partial: bool,
        total: usize,
        matched: Vec<PaletteRow>,
    ) -> Vec<PaletteRow> {
        if PaletteQuery(query).parse_completion_query().is_none() {
            return matched;
        }
        if self.0.is_empty() && !partial {
            return matched;
        }
        let trimmed = query.trim();
        let leads =
            NavigationText::new(trimmed).looks_like_path() || PaletteQuery(trimmed).names_a_file();
        let mut files = Vec::with_capacity(self.0.len());
        let mut listed = Vec::with_capacity(self.0.len());
        for entry in self.0 {
            files.push(PaletteRow::from(entry));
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
        if total > self.0.len() {
            merged.push(PaletteRow {
                kind: PaletteRowKind::Disabled,
                display: CommandBarResultItem {
                    leading: "+".to_string(),
                    title: translate_with(
                        "command-more-matches",
                        &[
                            ("shown", TranslationValue::Number(self.0.len() as i64)),
                            ("total", TranslationValue::Number(total as i64)),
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
