use super::PaletteRow;
use super::files::{MatchingPageRows, StackIconLookup};
use vmux_api::PageIcon;
use vmux_api::command_bar::{CommandBarCommandEntry, CommandBarPage, CommandBarTab, HistoryEntry};
use vmux_path::{NavigationAnalysis, NavigationText};

#[derive(Clone, Copy)]
pub(super) struct PaletteSearchInput<'a> {
    pub(super) tabs: &'a [CommandBarTab],
    pub(super) commands: &'a [CommandBarCommandEntry],
    pub(super) pages: &'a [CommandBarPage],
    pub(super) history: &'a [HistoryEntry],
}

pub(super) struct SearchQuery<'a> {
    pub(super) input: PaletteSearchInput<'a>,
    pub(super) query: &'a str,
}

struct MatchingCommands<'a>(&'a [CommandBarCommandEntry], &'a str, &'a str);

impl From<MatchingCommands<'_>> for Vec<PaletteRow> {
    fn from(MatchingCommands(commands, search, search_lower): MatchingCommands<'_>) -> Self {
        let mut items = Vec::new();
        for command in commands {
            if search.is_empty()
                || command.name.to_lowercase().contains(search_lower)
                || command.id.contains(search_lower)
            {
                items.push(PaletteRow::from(command));
            }
        }
        items
    }
}

impl From<SearchQuery<'_>> for Vec<PaletteRow> {
    fn from(SearchQuery { input, query }: SearchQuery<'_>) -> Self {
        let q = query.trim();
        if q.is_empty() {
            let mut items = vec![PaletteRow::from((String::new(), false))];
            for tab in input.tabs {
                if !tab.is_active {
                    items.push(PaletteRow::from((
                        tab,
                        PageIcon::from(StackIconLookup(input.pages, &tab.url)),
                    )));
                }
            }
            items.extend(Self::from(MatchingPageRows(input.pages, "")));
            for command in input.commands {
                items.push(PaletteRow::from(command));
            }
            return items;
        }
        let (starts_with_cmd, search) = match q.strip_prefix('>') {
            Some(rest) => (true, rest.trim()),
            None => (false, q),
        };
        let search_lower = search.to_lowercase();
        let mut items = Vec::new();
        if starts_with_cmd {
            items.extend(Self::from(MatchingCommands(
                input.commands,
                search,
                &search_lower,
            )));
        } else if !NavigationAnalysis::from(NavigationText(search)).looks_like_path {
            items.extend(Self::from(MatchingPageRows(input.pages, &search_lower)));
        }
        if !starts_with_cmd || !search.is_empty() {
            for tab in input.tabs {
                if tab.is_active {
                    continue;
                }
                if search.is_empty()
                    || tab.title.to_lowercase().contains(&search_lower)
                    || tab.url.to_lowercase().contains(&search_lower)
                {
                    items.push(PaletteRow::from((
                        tab,
                        PageIcon::from(StackIconLookup(input.pages, &tab.url)),
                    )));
                }
            }
        }
        if !starts_with_cmd {
            for entry in input.history.iter().take(5) {
                if !entry.url.starts_with("file://") {
                    items.push(PaletteRow::from(entry));
                }
            }
            items.extend(Self::from(MatchingCommands(
                input.commands,
                search,
                &search_lower,
            )));
        }
        if !search.is_empty() {
            items.push(PaletteRow::from((
                search.to_string(),
                NavigationAnalysis::from(NavigationText(search)).looks_like_url,
            )));
        }
        items
    }
}

#[cfg(test)]
impl PaletteSearchInput<'_> {
    pub(super) fn search_rows(self, query: &str) -> Vec<PaletteRow> {
        Vec::from(SearchQuery { input: self, query })
    }
}
