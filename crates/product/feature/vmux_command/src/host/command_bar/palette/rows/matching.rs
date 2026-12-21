use super::PaletteRow;
use super::files::PalettePages;
use vmux_api::command_bar::{CommandBarCommandEntry, CommandBarPage, CommandBarTab, HistoryEntry};
use vmux_path::NavigationText;

#[derive(Clone, Copy)]
pub(super) struct PaletteSearchInput<'a> {
    pub(super) tabs: &'a [CommandBarTab],
    pub(super) commands: &'a [CommandBarCommandEntry],
    pub(super) pages: &'a [CommandBarPage],
    pub(super) history: &'a [HistoryEntry],
}

impl PaletteSearchInput<'_> {
    pub(super) fn search_rows(self, query: &str) -> Vec<PaletteRow> {
        let q = query.trim();
        if q.is_empty() {
            return self.empty_search_rows();
        }
        let (starts_with_cmd, search) = match q.strip_prefix('>') {
            Some(rest) => (true, rest.trim()),
            None => (false, q),
        };
        let search_lower = search.to_lowercase();
        let mut items = Vec::new();
        if starts_with_cmd {
            self.push_matching_commands(&mut items, search, &search_lower);
        } else if !NavigationText::new(search).looks_like_path() {
            items.extend(PalettePages(self.pages).results(&search_lower));
        }
        if !starts_with_cmd || !search.is_empty() {
            self.push_matching_tabs(&mut items, search, &search_lower);
        }
        if !starts_with_cmd {
            for entry in self.history.iter().take(5) {
                if !entry.url.starts_with("file://") {
                    items.push(PaletteRow::from(entry));
                }
            }
            self.push_matching_commands(&mut items, search, &search_lower);
        }
        if !search.is_empty() {
            items.push(PaletteRow::navigate(
                search.to_string(),
                NavigationText::new(search).looks_like_url(),
            ));
        }
        items
    }

    fn empty_search_rows(self) -> Vec<PaletteRow> {
        let mut items = vec![PaletteRow::navigate(String::new(), false)];
        for tab in self.tabs {
            if !tab.is_active {
                items.push(PaletteRow::from((
                    tab,
                    PalettePages(self.pages).stack_icon_for(&tab.url),
                )));
            }
        }
        items.extend(PalettePages(self.pages).results(""));
        for command in self.commands {
            items.push(PaletteRow::from(command));
        }
        items
    }

    fn push_matching_commands(self, items: &mut Vec<PaletteRow>, search: &str, search_lower: &str) {
        for command in self.commands {
            if search.is_empty()
                || command.name.to_lowercase().contains(search_lower)
                || command.id.contains(search_lower)
            {
                items.push(PaletteRow::from(command));
            }
        }
    }

    fn push_matching_tabs(self, items: &mut Vec<PaletteRow>, search: &str, search_lower: &str) {
        for tab in self.tabs {
            if tab.is_active {
                continue;
            }
            if search.is_empty()
                || tab.title.to_lowercase().contains(search_lower)
                || tab.url.to_lowercase().contains(search_lower)
            {
                items.push(PaletteRow::from((
                    tab,
                    PalettePages(self.pages).stack_icon_for(&tab.url),
                )));
            }
        }
    }
}
