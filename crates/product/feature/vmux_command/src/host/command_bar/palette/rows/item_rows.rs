use super::{PaletteRow, PaletteRowKind, PaletteRowsSnapshot};
use vmux_api::PageIcon;
use vmux_api::command_bar::{
    CommandBarCommandEntry, CommandBarPage, CommandBarPick, CommandBarResultItem, CommandBarTab,
};
use vmux_ui::i18n::translate;

pub(super) struct PaletteItemRows<'a>(#[allow(dead_code)] &'a PaletteRowsSnapshot);

impl PaletteItemRows<'_> {
    pub(super) fn pick_row(label: String, pick: CommandBarPick) -> PaletteRow {
        let display = CommandBarResultItem {
            title: label,
            trailing: "\u{21b5}".to_string(),
            ..Default::default()
        };
        PaletteRow {
            kind: PaletteRowKind::Pick,
            display,
            pick: Some(pick),
            ..Default::default()
        }
    }

    pub(super) fn stack_row(tab: &CommandBarTab, icon: PageIcon) -> PaletteRow {
        let trailing = if tab.location.is_empty() {
            translate("command-stack")
        } else {
            tab.location.clone()
        };
        let display = CommandBarResultItem {
            title: tab.title.clone(),
            subtitle: tab.url.clone(),
            url: tab.url.clone(),
            icon,
            trailing,
            ..Default::default()
        };
        PaletteRow {
            kind: PaletteRowKind::Stack,
            display,
            tab: Some((tab.pane_id, tab.tab_index as usize)),
            ..Default::default()
        }
    }

    pub(super) fn command_row(command: &CommandBarCommandEntry) -> PaletteRow {
        let display = CommandBarResultItem {
            leading: ">_".to_string(),
            title: command.name.clone(),
            trailing: command.shortcut.clone(),
            ..Default::default()
        };
        PaletteRow {
            kind: PaletteRowKind::Command,
            display,
            command_id: command.id.clone(),
            command_name: command.name.clone(),
            ..Default::default()
        }
    }

    pub(super) fn page_row(page: &CommandBarPage, prompt_target: bool) -> PaletteRow {
        let trailing = if page.shortcut.is_empty() {
            translate("command-new-tab")
        } else {
            page.shortcut.clone()
        };
        let display = CommandBarResultItem {
            title: page.title.clone(),
            subtitle: page.url.clone(),
            url: page.url.clone(),
            icon: page.icon.clone(),
            trailing,
            ..Default::default()
        };
        PaletteRow {
            kind: PaletteRowKind::Page,
            display,
            page_title: page.title.clone(),
            page_icon: page.icon.clone(),
            page_shortcut: page.shortcut.clone(),
            page_is_local: page.is_local,
            page_health: page.health,
            page_detail: page.detail.clone(),
            prompt_target,
            prompt_hint: false,
            ..Default::default()
        }
    }

    pub(super) fn apply_prompt_hint(row: &mut PaletteRow, prompt_hint: bool) {
        row.prompt_hint = prompt_hint;
        if prompt_hint {
            row.display.title = format!("Ask {}", row.page_title);
            row.display.subtitle.clear();
            row.display.trailing = translate("command-prompt");
        } else {
            row.display.title.clone_from(&row.page_title);
            row.display.subtitle.clone_from(&row.display.url);
            row.display.trailing = if row.page_shortcut.is_empty() {
                translate("command-new-tab")
            } else {
                row.page_shortcut.clone()
            };
        }
    }
}
