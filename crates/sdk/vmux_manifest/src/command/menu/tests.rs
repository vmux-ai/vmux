use std::slice;

use bevy_app::prelude::*;
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::*;
use bevy_input::keyboard::KeyCode;
use vmux_api::BuiltinIcon;
use vmux_i18n::Locale;

use super::*;
use crate::command::{
    Binding, CommandDefinition, CommandInvocation, CommandRuntimePlugin, CommandShortcut, KeyCombo,
    KeyContext, Keymap, Modifiers, ResolvedLocale, Shortcut, Source, When,
};

fn definition(id: &str, label: &str, group: &str) -> CommandDefinition {
    CommandDefinition {
        id: id.to_string(),
        label: label.to_string(),
        group: group.to_string(),
        ..Default::default()
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
struct ToggleBookmarkMessage;

impl TryFrom<&CommandInvocation> for ToggleBookmarkMessage {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "bookmark_toggle")
            .then_some(Self)
            .ok_or(())
    }
}

fn contribution(surface: MenuSurface, scope: &str, command_id: &str) -> MenuContribution {
    MenuContribution {
        surface,
        scope: scope.to_string(),
        command_id: command_id.to_string(),
        ..Default::default()
    }
}

fn section(group: &str, order: i32) -> MenuSection {
    MenuSection {
        group: group.to_string(),
        order,
    }
}

#[test]
fn when_clauses_filter_items_and_collapse_empty_sections_and_separators() {
    let open = definition("item_open", "Open", "Item");
    let move_root = definition("item_move_root", "Move to Root", "Item");
    let remove = definition("item_remove", "Remove", "Item");

    let c_open = MenuContribution {
        section: section("primary", 0),
        order: 0,
        ..contribution(MenuSurface::ContextMenu, "item", "item_open")
    };
    let c_move = MenuContribution {
        section: section("move", 10),
        order: 0,
        when: When::try_from("item.nested && !item.locked").ok(),
        ..contribution(MenuSurface::ContextMenu, "item", "item_move_root")
    };
    let c_remove = MenuContribution {
        section: section("danger", 20),
        order: 0,
        when: When::try_from("!item.readonly").ok(),
        ..contribution(MenuSurface::ContextMenu, "item", "item_remove")
    };

    let definitions = [&open, &move_root, &remove];
    let contributions = [&c_open, &c_move, &c_remove];
    let locale = Locale::from("en-US");

    let nested_ctx: CommandContext = ["item.nested"].into_iter().collect();
    let nested = ResolvedMenu::from(MenuResolveInput {
        surface: MenuSurface::ContextMenu,
        scope: "item",
        definitions: &definitions,
        contributions: &contributions,
        keymap: None,
        context: &nested_ctx,
        locale: &locale,
        include_default_definitions: false,
        excluded_command_ids: &[],
    });
    assert_eq!(
        nested
            .items
            .iter()
            .map(|item| (item.kind, item.command_id.as_str()))
            .collect::<Vec<_>>(),
        vec![
            (ResolvedMenuItemKind::Command, "item_open"),
            (ResolvedMenuItemKind::Separator, ""),
            (ResolvedMenuItemKind::Command, "item_move_root"),
            (ResolvedMenuItemKind::Separator, ""),
            (ResolvedMenuItemKind::Command, "item_remove"),
        ]
    );

    let root_ctx = CommandContext::default();
    let collapsed = ResolvedMenu::from(MenuResolveInput {
        surface: MenuSurface::ContextMenu,
        scope: "item",
        definitions: &definitions,
        contributions: &contributions,
        keymap: None,
        context: &root_ctx,
        locale: &locale,
        include_default_definitions: false,
        excluded_command_ids: &[],
    });
    assert_eq!(
        collapsed
            .items
            .iter()
            .map(|item| (item.kind, item.command_id.as_str()))
            .collect::<Vec<_>>(),
        vec![
            (ResolvedMenuItemKind::Command, "item_open"),
            (ResolvedMenuItemKind::Separator, ""),
            (ResolvedMenuItemKind::Command, "item_remove"),
        ]
    );

    let readonly_ctx: CommandContext = ["item.readonly"].into_iter().collect();
    let no_trailing = ResolvedMenu::from(MenuResolveInput {
        surface: MenuSurface::ContextMenu,
        scope: "item",
        definitions: &definitions,
        contributions: &contributions,
        keymap: None,
        context: &readonly_ctx,
        locale: &locale,
        include_default_definitions: false,
        excluded_command_ids: &[],
    });
    assert_eq!(
        no_trailing
            .items
            .iter()
            .map(|item| (item.kind, item.command_id.as_str()))
            .collect::<Vec<_>>(),
        vec![(ResolvedMenuItemKind::Command, "item_open")]
    );
}

#[test]
fn section_ordering_and_item_ordering_are_deterministic_and_deduplicate_by_specificity() {
    let alpha = definition("cmd_alpha", "Alpha", "Test");
    let beta = definition("cmd_beta", "Beta", "Test");

    let c_beta = MenuContribution {
        section: section("second", 20),
        order: 5,
        ..contribution(MenuSurface::ContextMenu, "ctx", "cmd_beta")
    };
    let c_alpha_generic = MenuContribution {
        section: section("first", 10),
        order: 1,
        label_override: Some("Generic Alpha".to_string()),
        ..contribution(MenuSurface::ContextMenu, "ctx", "cmd_alpha")
    };
    let c_alpha_specific = MenuContribution {
        section: section("first", 10),
        order: 0,
        label_override: Some("Specific Alpha".to_string()),
        when: When::try_from("pane.focused").ok(),
        ..contribution(MenuSurface::ContextMenu, "ctx", "cmd_alpha")
    };

    let definitions = [&alpha, &beta];
    let contributions = [&c_beta, &c_alpha_generic, &c_alpha_specific];
    let ctx: CommandContext = ["pane.focused"].into_iter().collect();
    let locale = Locale::from("en-US");

    let resolved = ResolvedMenu::from(MenuResolveInput {
        surface: MenuSurface::ContextMenu,
        scope: "ctx",
        definitions: &definitions,
        contributions: &contributions,
        keymap: None,
        context: &ctx,
        locale: &locale,
        include_default_definitions: false,
        excluded_command_ids: &[],
    });

    assert_eq!(resolved.items.len(), 3);
    assert_eq!(resolved.items[0].command_id, "cmd_alpha");
    assert_eq!(resolved.items[0].label, "Specific Alpha");
    assert_eq!(resolved.items[1].kind, ResolvedMenuItemKind::Separator);
    assert_eq!(resolved.items[2].command_id, "cmd_beta");
}

#[test]
fn keymap_overrides_attach_accelerators_and_shortcut_labels_and_respect_when() {
    let mut def = CommandDefinition {
        native_menu: true,
        accelerator: Some("super+r".to_string()),
        shortcuts: vec![CommandShortcut {
            chord: false,
            key: "Super+r".to_string(),
            when: None,
            repeatable: false,
        }],
        ..definition("browser_reload", "Reload", "Browser")
    };
    def.toolbar = Some(crate::command::CommandToolbar {
        icon: BuiltinIcon::Planet,
        rank: 1,
    });
    let mut keymap = Keymap::from(slice::from_ref(&def));
    keymap.extend([(
        Source::Settings,
        Binding {
            shortcut: Shortcut::Direct(KeyCombo {
                key: KeyCode::KeyR,
                modifiers: Modifiers {
                    ctrl: true,
                    shift: true,
                    alt: false,
                    super_key: false,
                },
            }),
            command: "browser_reload".to_string(),
            when: When::try_from("browser.focused").ok(),
            repeatable: false,
        },
    )]);

    let definitions = [&def];
    let locale = Locale::from("en-US");

    let default_ctx = CommandContext::default();
    let default_menu = ResolvedMenu::from(MenuResolveInput {
        surface: MenuSurface::NativeBar,
        scope: "",
        definitions: &definitions,
        contributions: &[],
        keymap: Some(&keymap.0),
        context: &default_ctx,
        locale: &locale,
        include_default_definitions: true,
        excluded_command_ids: &[],
    });
    assert_eq!(default_menu.items.len(), 2);
    let browser_sub = &default_menu.items[0];
    assert_eq!(browser_sub.kind, ResolvedMenuItemKind::Submenu);
    assert_eq!(browser_sub.parent, None);
    assert_eq!(browser_sub.message_id.as_deref(), Some("menu-browser"));
    let reload_item = &default_menu.items[1];
    assert_eq!(reload_item.parent, Some(0));
    assert_eq!(reload_item.accelerator.as_deref(), Some("super+r"));
    assert_eq!(reload_item.shortcut_label, "⌘R");
    assert_eq!(reload_item.icon, Some(BuiltinIcon::Planet));

    let focused_ctx: CommandContext = ["browser.focused"].into_iter().collect();
    let focused_menu = ResolvedMenu::from(MenuResolveInput {
        surface: MenuSurface::NativeBar,
        scope: "",
        definitions: &definitions,
        contributions: &[],
        keymap: Some(&keymap.0),
        context: &focused_ctx,
        locale: &locale,
        include_default_definitions: true,
        excluded_command_ids: &[],
    });
    let item = &focused_menu.items[1];
    assert_eq!(item.parent, Some(0));
    assert_eq!(item.accelerator.as_deref(), Some("ctrl+shift+r"));
    assert_eq!(item.shortcut_label, "⌃⇧R");
}

#[test]
fn disabled_and_checked_flags_evaluate_from_when_clauses_and_context_overrides() {
    let toggle = definition("view_wrap", "Word Wrap", "View");
    let save = definition("file_save", "Save", "File");

    let c_toggle = MenuContribution {
        checked_when: When::try_from("editor.wrap").ok(),
        checkable: true,
        ..contribution(MenuSurface::ContextMenu, "editor", "view_wrap")
    };
    let c_save = MenuContribution {
        disabled_when: When::try_from("!editor.dirty").ok(),
        ..contribution(MenuSurface::ContextMenu, "editor", "file_save")
    };

    let definitions = [&toggle, &save];
    let contributions = [&c_toggle, &c_save];
    let locale = Locale::from("en-US");

    let clean_ctx = CommandContext::default();
    let clean = ResolvedMenu::from(MenuResolveInput {
        surface: MenuSurface::ContextMenu,
        scope: "editor",
        definitions: &definitions,
        contributions: &contributions,
        keymap: None,
        context: &clean_ctx,
        locale: &locale,
        include_default_definitions: false,
        excluded_command_ids: &[],
    });
    assert_eq!(clean.items[0].checked, Some(false));
    assert!(clean.items[0].enabled);
    assert_eq!(clean.items[1].checked, None);
    assert!(!clean.items[1].enabled);

    let mut active_ctx: CommandContext = ["editor.wrap", "editor.dirty"].into_iter().collect();
    active_ctx.disabled_commands.insert("view_wrap".to_string());
    let active = ResolvedMenu::from(MenuResolveInput {
        surface: MenuSurface::ContextMenu,
        scope: "editor",
        definitions: &definitions,
        contributions: &contributions,
        keymap: None,
        context: &active_ctx,
        locale: &locale,
        include_default_definitions: false,
        excluded_command_ids: &[],
    });
    assert_eq!(active.items[0].checked, Some(true));
    assert!(!active.items[0].enabled);
    assert!(active.items[1].enabled);

    let key_context: KeyContext = ["editor.wrap"].into_iter().map(str::to_string).collect();
    let from_key_context = CommandContext::from(&key_context);
    assert!(from_key_context.keys.contains("editor.wrap"));
}

#[test]
fn ecs_plugin_syncs_resolved_menu_and_dispatches_enabled_command_round_trip() {
    let mut app = App::new();
    app.add_plugins(CommandRuntimePlugin)
        .add_message::<ToggleBookmarkMessage>();
    app.world_mut()
        .spawn((Name::new("Locale"), ResolvedLocale(Locale::from("en-US"))));

    app.world_mut().spawn((
        CommandDefinition {
            shortcuts: vec![CommandShortcut {
                chord: false,
                key: "Super+d".to_string(),
                when: None,
                repeatable: false,
            }],
            ..definition("bookmark_toggle", "Toggle Bookmark", "Bookmark")
        },
        crate::command::CommandMessageBinding::<ToggleBookmarkMessage>::default(),
    ));
    app.world_mut().spawn(MenuContribution {
        surface: MenuSurface::ContextMenu,
        scope: "page".to_string(),
        command_id: "bookmark_toggle".to_string(),
        when: When::try_from("page.ready").ok(),
        disabled_when: When::try_from("page.readonly").ok(),
        checked_when: When::try_from("page.bookmarked").ok(),
        checkable: true,
        ..Default::default()
    });

    let target = app
        .world_mut()
        .spawn((
            MenuTarget {
                surface: MenuSurface::ContextMenu,
                scope: "page".to_string(),
                include_default_definitions: false,
            },
            CommandContext::from_iter(["page.ready", "page.readonly"]),
        ))
        .id();

    app.update();

    let resolved = app
        .world()
        .get::<ResolvedMenu>(target)
        .expect("resolved menu attached");
    assert_eq!(resolved.items.len(), 1);
    assert!(!resolved.items[0].enabled);
    assert_eq!(resolved.items[0].checked, Some(false));

    app.world_mut().write_message(MenuCommandSelected {
        caller: Entity::PLACEHOLDER,
        command_id: "bookmark_toggle".to_string(),
        surface: MenuSurface::ContextMenu,
        scope: "page".to_string(),
    });
    app.update();
    assert!(
        app.world_mut()
            .resource_mut::<Messages<ToggleBookmarkMessage>>()
            .drain()
            .next()
            .is_none(),
        "disabled menu command must not dispatch"
    );

    *app.world_mut()
        .get_mut::<CommandContext>(target)
        .expect("context") = CommandContext::from_iter(["page.ready", "page.bookmarked"]);
    app.update();

    let resolved = app
        .world()
        .get::<ResolvedMenu>(target)
        .expect("resolved menu updated");
    assert!(resolved.items[0].enabled);
    assert_eq!(resolved.items[0].checked, Some(true));

    app.world_mut().write_message(MenuCommandSelected {
        caller: Entity::PLACEHOLDER,
        command_id: "bookmark_toggle".to_string(),
        surface: MenuSurface::ContextMenu,
        scope: "page".to_string(),
    });
    app.update();

    let dispatched: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<ToggleBookmarkMessage>>()
        .drain()
        .collect();
    assert_eq!(dispatched, vec![ToggleBookmarkMessage]);
}
