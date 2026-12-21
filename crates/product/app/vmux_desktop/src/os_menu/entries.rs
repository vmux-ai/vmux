use std::collections::HashMap;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_command::{BindCommands, CommandCatalog, CommandDefinition, ResolvedLocale};
use vmux_i18n::{DEFAULT_LOCALE, Locale, TranslationValue};
use vmux_menu::{About, Entry, MenuBar, Predefined, Separator, Submenu};
use vmux_setting::SettingsLoadSet;

#[cfg(feature = "tray")]
use super::QuitAppMenuEntry;
use super::{CommandMenuEntry, HideWindowsMenuEntry, OsMenuState};

pub(super) struct OsMenuEntriesPlugin;

impl Plugin for OsMenuEntriesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup.after(SettingsLoadSet).after(BindCommands))
            .add_systems(Update, sync_locale);
    }
}

#[derive(Component)]
pub(super) struct LocalizedSubmenu(String);

#[derive(SystemParam)]
struct MenuLocale<'w, 's> {
    state: Single<'w, 's, &'static mut OsMenuState>,
}

impl MenuLocale<'_, '_> {
    fn close_product_label(&self) -> String {
        self.state.locale.translate_with(
            "menu-close-product",
            &[(
                "product",
                TranslationValue::String(vmux_profile::Product::name()),
            )],
        )
    }

    fn localized_command_leaf(&self, definition: &CommandDefinition) -> String {
        let name = CommandCatalog::localized_name(definition, self.state.locale.as_str());
        name.rsplit(" > ").next().unwrap_or(&name).to_string()
    }
}

#[derive(SystemParam)]
struct MenuSpawner<'w, 's> {
    commands: Commands<'w, 's>,
}

impl MenuSpawner<'_, '_> {
    fn spawn_application_menu(&mut self, bar: Entity, locale: &MenuLocale) {
        let app_name = env!("VMUX_BUILD_TITLE").to_string();
        let version = match env!("VMUX_BUILD_PROFILE") {
            "local" | "dev" => {
                format!("v{} ({})", env!("CARGO_PKG_VERSION"), env!("VMUX_GIT_HASH"))
            }
            _ => format!("v{}", env!("CARGO_PKG_VERSION")),
        };
        let app_menu = self
            .commands
            .spawn((
                Submenu::new(app_name),
                ChildOf(bar),
                children![
                    (
                        Predefined::About,
                        About {
                            version: Some(version),
                            copyright: Some(String::new()),
                            ..default()
                        },
                    ),
                    Separator,
                    (
                        Name::new("Close Vmux menu item"),
                        Entry::new(locale.close_product_label(), true)
                            .with_id("app_quit")
                            .with_accelerator("super+q"),
                        HideWindowsMenuEntry,
                    ),
                ],
            ))
            .id();
        #[cfg(feature = "tray")]
        self.commands.spawn((
            Name::new("Quit Vmux menu item"),
            Entry::new(locale.state.locale.translate("tray-quit"), true)
                .with_id("app_force_quit")
                .with_accelerator("alt+super+q"),
            QuitAppMenuEntry,
            ChildOf(app_menu),
        ));
        #[cfg(not(feature = "tray"))]
        let _ = app_menu;
    }
}

fn setup(
    mut spawner: MenuSpawner,
    definitions: Query<(Entity, &CommandDefinition)>,
    resolved_locale: Option<Res<ResolvedLocale>>,
    mut menu_locale: MenuLocale,
) {
    let locale = resolved_locale
        .as_deref()
        .map(|resolved| resolved.0.clone())
        .unwrap_or_else(Locale::preferred);
    let english = Locale::from(DEFAULT_LOCALE);
    menu_locale.state.locale = locale;

    let bar = spawner
        .commands
        .spawn((Name::new("Application menu bar"), MenuBar))
        .id();
    spawner.spawn_application_menu(bar, &menu_locale);

    let mut submenus = HashMap::<(Entity, String), Entity>::new();
    for (command_entity, definition) in &definitions {
        if definition.hidden || !definition.native_menu {
            continue;
        }
        let mut parent = bar;
        let mut has_group = false;
        for (index, segment) in definition.group.split(" > ").enumerate() {
            if segment.is_empty() {
                continue;
            }
            has_group = true;
            let key = (parent, segment.to_string());
            parent = if let Some(&existing) = submenus.get(&key) {
                existing
            } else {
                let mut message_id = definition
                    .group_message_ids
                    .get(index)
                    .map(|id| id.trim())
                    .filter(|id| !id.is_empty())
                    .map(str::to_string);
                if message_id.is_none() {
                    let kebab = segment
                        .split_whitespace()
                        .map(str::to_ascii_lowercase)
                        .collect::<Vec<_>>()
                        .join("-");
                    let primary = if index == 0 {
                        format!("menu-{kebab}")
                    } else {
                        format!("command-group-{kebab}")
                    };
                    if english.translate(&primary) != primary {
                        message_id = Some(primary);
                    } else if index > 0 {
                        let fallback = format!("menu-{kebab}");
                        if english.translate(&fallback) != fallback {
                            message_id = Some(fallback);
                        }
                    }
                }
                let title = match &message_id {
                    Some(id) => menu_locale.state.locale.translate(id),
                    None => segment.to_string(),
                };
                let mut submenu = spawner
                    .commands
                    .spawn((Submenu::new(title), ChildOf(parent)));
                if let Some(id) = message_id {
                    submenu.insert(LocalizedSubmenu(id));
                }
                let entity = submenu.id();
                submenus.insert(key, entity);
                entity
            };
        }
        if !has_group {
            continue;
        }
        let mut entry = Entry::new(menu_locale.localized_command_leaf(definition), true)
            .with_id(&definition.id);
        let accelerator = definition.accelerator.as_deref().or_else(|| {
            definition.shortcuts.iter().find_map(|shortcut| {
                if shortcut.when.is_some() || shortcut.chord {
                    return None;
                }
                Some(shortcut.key.as_str())
            })
        });
        if let Some(accelerator) = accelerator {
            entry = entry.with_accelerator(accelerator);
        }
        spawner
            .commands
            .spawn((entry, CommandMenuEntry(command_entity), ChildOf(parent)));
    }

    spawner.commands.spawn((
        Submenu::standard_edit(menu_locale.state.locale.translate("menu-edit")),
        LocalizedSubmenu("menu-edit".to_string()),
        ChildOf(bar),
    ));
}

fn sync_locale(
    resolved_locale: Option<Res<ResolvedLocale>>,
    mut menu_locale: MenuLocale,
    mut submenus: Query<(&mut Submenu, &LocalizedSubmenu)>,
    mut close_entries: Query<&mut Entry, (With<HideWindowsMenuEntry>, Without<CommandMenuEntry>)>,
    #[cfg(feature = "tray")] mut quit_entries: Query<
        &mut Entry,
        (
            With<QuitAppMenuEntry>,
            Without<HideWindowsMenuEntry>,
            Without<CommandMenuEntry>,
        ),
    >,
    mut command_entries: Query<(&mut Entry, &CommandMenuEntry), Without<HideWindowsMenuEntry>>,
    definitions: Query<&CommandDefinition>,
) {
    let Some(resolved) = resolved_locale else {
        return;
    };
    if !resolved.is_changed() && menu_locale.state.locale == resolved.0 {
        return;
    }
    menu_locale.state.locale = resolved.0.clone();
    for (mut submenu, localized) in &mut submenus {
        submenu.title = menu_locale.state.locale.translate(&localized.0);
    }
    let close_label = menu_locale.close_product_label();
    for mut entry in &mut close_entries {
        entry.label.clone_from(&close_label);
    }
    #[cfg(feature = "tray")]
    {
        let quit_label = menu_locale.state.locale.translate("tray-quit");
        for mut entry in &mut quit_entries {
            entry.label.clone_from(&quit_label);
        }
    }
    for (mut entry, command_entry) in &mut command_entries {
        if let Ok(definition) = definitions.get(command_entry.0) {
            entry.label = menu_locale.localized_command_leaf(definition);
        }
    }
}
