use std::collections::HashMap;

use bevy::prelude::*;
use vmux_command::{BindCommands, CommandDefinition, LocalizedCommandName, ResolvedLocale};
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

struct MenuLabels<'a>(&'a Locale);

impl MenuLabels<'_> {
    fn close_product(&self) -> String {
        self.0.translate_with(
            "menu-close-product",
            &[(
                "product",
                TranslationValue::String(vmux_profile::Product::name()),
            )],
        )
    }

    fn command_leaf(&self, definition: &CommandDefinition) -> String {
        let name = LocalizedCommandName::from((definition, self.0.as_str())).0;
        name.rsplit(" > ").next().unwrap_or(&name).to_string()
    }
}

struct SpawnApplicationMenu {
    bar: Entity,
    locale: Locale,
}

impl Command for SpawnApplicationMenu {
    type Out = ();

    fn apply(self, world: &mut World) {
        let app_name = env!("VMUX_BUILD_TITLE").to_string();
        let version = match env!("VMUX_BUILD_PROFILE") {
            "local" | "dev" => {
                format!("v{} ({})", env!("CARGO_PKG_VERSION"), env!("VMUX_GIT_HASH"))
            }
            _ => format!("v{}", env!("CARGO_PKG_VERSION")),
        };
        let app_menu = world
            .spawn((
                Submenu::new(app_name),
                ChildOf(self.bar),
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
                        Entry::new(MenuLabels(&self.locale).close_product(), true)
                            .with_id("app_quit")
                            .with_accelerator("super+q"),
                        HideWindowsMenuEntry,
                    ),
                ],
            ))
            .id();
        #[cfg(feature = "tray")]
        world.spawn((
            Name::new("Quit Vmux menu item"),
            Entry::new(self.locale.translate("tray-quit"), true)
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
    mut commands: Commands,
    definitions: Query<(Entity, &CommandDefinition)>,
    resolved_locale: Option<Res<ResolvedLocale>>,
    mut menu_state: Single<&mut OsMenuState>,
) {
    let locale = resolved_locale
        .as_deref()
        .map(|resolved| resolved.0.clone())
        .unwrap_or_else(Locale::preferred);
    let english = Locale::from(DEFAULT_LOCALE);
    menu_state.locale = locale;

    let bar = commands
        .spawn((Name::new("Application menu bar"), MenuBar))
        .id();
    commands.queue(SpawnApplicationMenu {
        bar,
        locale: menu_state.locale.clone(),
    });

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
                    Some(id) => menu_state.locale.translate(id),
                    None => segment.to_string(),
                };
                let mut submenu = commands.spawn((Submenu::new(title), ChildOf(parent)));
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
        let mut entry = Entry::new(
            MenuLabels(&menu_state.locale).command_leaf(definition),
            true,
        )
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
        commands.spawn((entry, CommandMenuEntry(command_entity), ChildOf(parent)));
    }

    commands.spawn((
        Submenu::standard_edit(menu_state.locale.translate("menu-edit")),
        LocalizedSubmenu("menu-edit".to_string()),
        ChildOf(bar),
    ));
}

fn sync_locale(
    resolved_locale: Option<Res<ResolvedLocale>>,
    mut menu_state: Single<&mut OsMenuState>,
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
    if !resolved.is_changed() && menu_state.locale == resolved.0 {
        return;
    }
    menu_state.locale = resolved.0.clone();
    let labels = MenuLabels(&menu_state.locale);
    for (mut submenu, localized) in &mut submenus {
        submenu.title = menu_state.locale.translate(&localized.0);
    }
    let close_label = labels.close_product();
    for mut entry in &mut close_entries {
        entry.label.clone_from(&close_label);
    }
    #[cfg(feature = "tray")]
    {
        let quit_label = menu_state.locale.translate("tray-quit");
        for mut entry in &mut quit_entries {
            entry.label.clone_from(&quit_label);
        }
    }
    for (mut entry, command_entry) in &mut command_entries {
        if let Ok(definition) = definitions.get(command_entry.0) {
            entry.label = labels.command_leaf(definition);
        }
    }
}
