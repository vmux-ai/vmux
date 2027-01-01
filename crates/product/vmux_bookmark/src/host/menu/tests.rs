use super::contributions::{SCOPE_ENTRY, SCOPE_FOLDER, SCOPE_PIN, ScopeMenu};
use super::*;
use vmux_i18n::LocalizedText;
use vmux_manifest::command::{CommandContext, ResolvedMenu};

#[test]
fn root_entry_without_folders_collapses_empty_move_section_separator() {
    let locale = Locale::from("en-US");
    let context = CommandContext::default();
    let resolved = ResolvedMenu::from(ScopeMenu {
        scope: SCOPE_ENTRY,
        extra: &[],
        context: &context,
        locale: &locale,
    });
    assert_eq!(
        resolved
            .items
            .iter()
            .map(|item| (item.kind, item.command_id.as_str()))
            .collect::<Vec<_>>(),
        vec![
            (ResolvedMenuItemKind::Command, "bookmark.open"),
            (ResolvedMenuItemKind::Command, "bookmark.rename"),
            (ResolvedMenuItemKind::Command, "bookmark.pin"),
            (ResolvedMenuItemKind::Separator, ""),
            (ResolvedMenuItemKind::Command, "bookmark.remove"),
        ]
    );
}

#[test]
fn nested_pinned_entry_includes_unpin_and_move_section() {
    let locale = Locale::from("en-US");
    let context: CommandContext = ["bookmark.pinned", "bookmark.nested"].into_iter().collect();
    let resolved = ResolvedMenu::from(ScopeMenu {
        scope: SCOPE_ENTRY,
        extra: &[],
        context: &context,
        locale: &locale,
    });
    assert_eq!(
        resolved
            .items
            .iter()
            .map(|item| (item.kind, item.command_id.as_str()))
            .collect::<Vec<_>>(),
        vec![
            (ResolvedMenuItemKind::Command, "bookmark.open"),
            (ResolvedMenuItemKind::Command, "bookmark.rename"),
            (ResolvedMenuItemKind::Command, "bookmark.unpin"),
            (ResolvedMenuItemKind::Separator, ""),
            (ResolvedMenuItemKind::Command, "bookmark.move_root"),
            (ResolvedMenuItemKind::Separator, ""),
            (ResolvedMenuItemKind::Command, "bookmark.remove"),
        ]
    );
}

#[test]
fn folder_menu_toggles_expand_collapse_and_disables_add_without_active_page() {
    let locale = Locale::from("en-US");
    let collapsed_ctx: CommandContext = ["folder.collapsed"].into_iter().collect();
    let collapsed = ResolvedMenu::from(ScopeMenu {
        scope: SCOPE_FOLDER,
        extra: &[],
        context: &collapsed_ctx,
        locale: &locale,
    });
    assert_eq!(collapsed.items[0].command_id, "bookmark.toggle_folder");
    assert_eq!(
        collapsed.items[0].label,
        String::from(LocalizedText(&locale, "common-expand"))
    );
    assert_eq!(collapsed.items[1].command_id, "bookmark.add_current");
    assert!(!collapsed.items[1].enabled);

    let active_ctx: CommandContext = ["page.active"].into_iter().collect();
    let expanded = ResolvedMenu::from(ScopeMenu {
        scope: SCOPE_FOLDER,
        extra: &[],
        context: &active_ctx,
        locale: &locale,
    });
    assert_eq!(
        expanded.items[0].label,
        String::from(LocalizedText(&locale, "common-collapse"))
    );
    assert!(expanded.items[1].enabled);
}

#[test]
fn pin_menu_omits_remove_and_trailing_separator_when_not_bookmarked() {
    let locale = Locale::from("en-US");
    let pin_only = ResolvedMenu::from(ScopeMenu {
        scope: SCOPE_PIN,
        extra: &[],
        context: &CommandContext::default(),
        locale: &locale,
    });
    assert_eq!(
        pin_only
            .items
            .iter()
            .map(|item| (item.kind, item.command_id.as_str()))
            .collect::<Vec<_>>(),
        vec![
            (ResolvedMenuItemKind::Command, "bookmark.open"),
            (ResolvedMenuItemKind::Command, "bookmark.unpin"),
        ]
    );

    let bookmarked_ctx: CommandContext = ["bookmark.bookmarked"].into_iter().collect();
    let bookmarked = ResolvedMenu::from(ScopeMenu {
        scope: SCOPE_PIN,
        extra: &[],
        context: &bookmarked_ctx,
        locale: &locale,
    });
    assert_eq!(
        bookmarked
            .items
            .iter()
            .map(|item| (item.kind, item.command_id.as_str()))
            .collect::<Vec<_>>(),
        vec![
            (ResolvedMenuItemKind::Command, "bookmark.open"),
            (ResolvedMenuItemKind::Command, "bookmark.unpin"),
            (ResolvedMenuItemKind::Separator, ""),
            (ResolvedMenuItemKind::Command, "bookmark.remove"),
        ]
    );
}
