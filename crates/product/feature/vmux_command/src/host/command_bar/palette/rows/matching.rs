use super::files::PaletteMergedRows;
use super::item_rows::PaletteItemRows;
use super::nav_rows::PaletteNavRows;
use super::presentation::PaletteRowPresentation;
use super::{PaletteRow, PaletteRowsSnapshot};
use vmux_api::command_bar::{CommandBarCommandEntry, CommandBarPage, CommandBarTab, HistoryEntry};
use vmux_path::NavigationText;

pub(super) struct PaletteSearchRows<'a>(#[allow(dead_code)] &'a PaletteRowsSnapshot);

impl PaletteSearchRows<'_> {
    pub(super) fn search_rows(
        query: &str,
        tabs: &[CommandBarTab],
        commands: &[CommandBarCommandEntry],
        pages: &[CommandBarPage],
        history: &[HistoryEntry],
    ) -> Vec<PaletteRow> {
        let q = query.trim();
        if q.is_empty() {
            return Self::empty_search_rows(tabs, commands, pages);
        }
        let (starts_with_cmd, search) = match q.strip_prefix('>') {
            Some(rest) => (true, rest.trim()),
            None => (false, q),
        };
        let search_lower = search.to_lowercase();
        let mut items = Vec::new();
        if starts_with_cmd {
            Self::push_matching_commands(&mut items, commands, search, &search_lower);
        } else if !NavigationText::new(search).looks_like_path() {
            items.extend(PaletteMergedRows::page_results(pages, &search_lower));
        }
        if !starts_with_cmd || !search.is_empty() {
            Self::push_matching_tabs(&mut items, tabs, pages, search, &search_lower);
        }
        if !starts_with_cmd {
            for entry in history.iter().take(5) {
                if !entry.url.starts_with("file://") {
                    items.push(PaletteNavRows::history_row(entry));
                }
            }
            Self::push_matching_commands(&mut items, commands, search, &search_lower);
        }
        if !search.is_empty() {
            items.push(PaletteNavRows::navigate_row(
                search.to_string(),
                NavigationText::new(search).looks_like_url(),
            ));
        }
        items
    }

    fn empty_search_rows(
        tabs: &[CommandBarTab],
        commands: &[CommandBarCommandEntry],
        pages: &[CommandBarPage],
    ) -> Vec<PaletteRow> {
        let mut items = vec![PaletteNavRows::navigate_row(String::new(), false)];
        for tab in tabs {
            if !tab.is_active {
                items.push(PaletteItemRows::stack_row(
                    tab,
                    PaletteRowPresentation::stack_icon_for(pages, &tab.url),
                ));
            }
        }
        items.extend(PaletteMergedRows::page_results(pages, ""));
        for command in commands {
            items.push(PaletteItemRows::command_row(command));
        }
        items
    }

    fn push_matching_commands(
        items: &mut Vec<PaletteRow>,
        commands: &[CommandBarCommandEntry],
        search: &str,
        search_lower: &str,
    ) {
        for command in commands {
            if search.is_empty()
                || command.name.to_lowercase().contains(search_lower)
                || command.id.contains(search_lower)
            {
                items.push(PaletteItemRows::command_row(command));
            }
        }
    }

    fn push_matching_tabs(
        items: &mut Vec<PaletteRow>,
        tabs: &[CommandBarTab],
        pages: &[CommandBarPage],
        search: &str,
        search_lower: &str,
    ) {
        for tab in tabs {
            if tab.is_active {
                continue;
            }
            if search.is_empty()
                || tab.title.to_lowercase().contains(search_lower)
                || tab.url.to_lowercase().contains(search_lower)
            {
                items.push(PaletteItemRows::stack_row(
                    tab,
                    PaletteRowPresentation::stack_icon_for(pages, &tab.url),
                ));
            }
        }
    }
}
