use super::{PaletteRow, PaletteRowKind, PaletteRowsSnapshot};
use vmux_api::command_bar::{CommandBarResultItem, HistoryEntry, SearchEngine};
use vmux_api::{BuiltinIcon, PageIcon};
use vmux_path::UrlPresentation;
use vmux_ui::favicon::FaviconSource;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

pub(super) struct PaletteNavRows<'a>(#[allow(dead_code)] &'a PaletteRowsSnapshot);

impl PaletteNavRows<'_> {
    pub(super) fn navigate_row(url: String, is_url: bool) -> PaletteRow {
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
        let display = CommandBarResultItem {
            title,
            url,
            icon,
            trailing,
            ..Default::default()
        };
        PaletteRow {
            kind: PaletteRowKind::Navigate,
            display,
            is_url,
            ..Default::default()
        }
    }

    pub(super) fn search_row(engine: &SearchEngine, query: &str) -> PaletteRow {
        let url = engine.query_url(query);
        let favicon_url = FaviconSource::resolve("", &url).unwrap_or_default();
        let display = CommandBarResultItem {
            title: format!("Search with {}", engine.name),
            url,
            icon: PageIcon::Builtin(BuiltinIcon::Globe),
            favicon_url,
            trailing: "\u{21b5}".to_string(),
            ..Default::default()
        };
        PaletteRow {
            kind: PaletteRowKind::Search,
            display,
            search_query: query.to_string(),
            ..Default::default()
        }
    }

    pub(super) fn history_row(entry: &HistoryEntry) -> PaletteRow {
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
        PaletteRow {
            kind: PaletteRowKind::History,
            display,
            ..Default::default()
        }
    }

    pub(super) fn partial_index_row() -> PaletteRow {
        PaletteRow {
            kind: PaletteRowKind::Disabled,
            display: CommandBarResultItem {
                leading: "!".to_string(),
                title: translate("command-partial-index"),
                disabled: true,
                ..Default::default()
            },
            ..Default::default()
        }
    }
}
