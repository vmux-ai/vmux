use std::collections::HashMap;

use bevy::prelude::*;
use vmux_command::{BindCommands, CommandDefinition};
use vmux_layout::settings::ResolvedLocale;
use vmux_menu::{About, Entry, MenuBar, Predefined, Separator, Submenu};
use vmux_setting::SettingsLoadSet;
use vmux_ui::i18n::{DEFAULT_LOCALE, Locale, TranslationValue};

use super::{CommandMenuEntry, HideWindowsMenuEntry, OsMenuState};

pub(super) struct OsMenuEntriesPlugin;

impl Plugin for OsMenuEntriesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup.after(SettingsLoadSet).after(BindCommands))
            .add_systems(Update, sync_locale);
    }
}

#[derive(Component)]
pub(super) struct LocalizedSubmenu(&'static str);

impl LocalizedSubmenu {
    fn message_id(title: &str, locale: &Locale) -> Option<&'static str> {
        let english = Locale::from(DEFAULT_LOCALE);
        [
            "menu-scene",
            "menu-layout",
            "menu-terminal",
            "menu-browser",
            "menu-service",
            "menu-bookmark",
            "menu-edit",
            "command-group-interactive-mode",
            "command-group-window",
            "command-group-tab",
            "command-group-pane",
            "command-group-stack",
            "command-group-space",
            "command-group-navigation",
            "command-group-open",
            "command-group-view",
            "command-group-bar",
        ]
        .into_iter()
        .find(|message_id| {
            title == locale.translate(message_id) || title == english.translate(message_id)
        })
    }
}

fn close_product_label(locale: &Locale) -> String {
    locale.translate_with(
        "menu-close-product",
        &[(
            "product",
            TranslationValue::String(vmux_profile::Product::name()),
        )],
    )
}

fn localized_command_leaf(definition: &CommandDefinition, locale: &Locale) -> String {
    let localized = definition.localized_name(locale.as_str());
    localized
        .rsplit(" > ")
        .next()
        .unwrap_or(&localized)
        .to_string()
}

fn setup(
    mut commands: Commands,
    definitions: Query<(Entity, &CommandDefinition)>,
    resolved_locale: Option<Res<ResolvedLocale>>,
    mut state: Single<&mut OsMenuState>,
) {
    let locale = resolved_locale
        .as_deref()
        .map(|resolved| resolved.0.clone())
        .unwrap_or_else(Locale::preferred);
    let english = Locale::from(DEFAULT_LOCALE);
    state.locale = locale.clone();

    let bar = commands
        .spawn((Name::new("Application menu bar"), MenuBar))
        .id();
    spawn_application_menu(&mut commands, bar, &locale);
    spawn_command_menus(&mut commands, bar, &definitions, &english, &locale);
    spawn_standard_edit_menu(&mut commands, bar, &locale);
}

fn spawn_application_menu(commands: &mut Commands, bar: Entity, locale: &Locale) {
    let app_name = env!("VMUX_BUILD_TITLE").to_string();
    let version = match env!("VMUX_BUILD_PROFILE") {
        "local" | "dev" => format!("v{} ({})", env!("CARGO_PKG_VERSION"), env!("VMUX_GIT_HASH")),
        _ => format!("v{}", env!("CARGO_PKG_VERSION")),
    };
    commands.spawn((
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
                Entry::new(close_product_label(locale), true)
                    .with_id("app_quit")
                    .with_accelerator("super+q"),
                HideWindowsMenuEntry,
            ),
        ],
    ));
}

fn spawn_command_menus(
    commands: &mut Commands,
    bar: Entity,
    definitions: &Query<(Entity, &CommandDefinition)>,
    english: &Locale,
    locale: &Locale,
) {
    let mut submenus = HashMap::<(Entity, String), Entity>::new();
    for (command_entity, definition) in definitions {
        if definition.hidden || !definition.native_menu {
            continue;
        }
        let mut parent = bar;
        let mut has_group = false;
        for segment in definition.group.split(" > ") {
            if segment.is_empty() {
                continue;
            }
            has_group = true;
            let key = (parent, segment.to_string());
            parent = if let Some(&existing) = submenus.get(&key) {
                existing
            } else {
                let message_id = LocalizedSubmenu::message_id(segment, english);
                let title = message_id
                    .map(|id| locale.translate(id))
                    .unwrap_or_else(|| segment.to_string());
                let entity = commands.spawn((Submenu::new(title), ChildOf(parent))).id();
                if let Some(id) = message_id {
                    commands.entity(entity).insert(LocalizedSubmenu(id));
                }
                submenus.insert(key, entity);
                entity
            };
        }
        if !has_group {
            continue;
        }
        let mut entry =
            Entry::new(localized_command_leaf(definition, locale), true).with_id(&definition.id);
        if let Some(accelerator) = definition.native_menu_accelerator() {
            entry = entry.with_accelerator(accelerator);
        }
        commands.spawn((entry, CommandMenuEntry(command_entity), ChildOf(parent)));
    }
}

fn spawn_standard_edit_menu(commands: &mut Commands, bar: Entity, locale: &Locale) {
    commands.spawn((
        Submenu::standard_edit(locale.translate("menu-edit")),
        LocalizedSubmenu("menu-edit"),
        ChildOf(bar),
    ));
}

fn sync_locale(
    resolved_locale: Option<Res<ResolvedLocale>>,
    mut state: Single<&mut OsMenuState>,
    mut submenus: Query<(&mut Submenu, &LocalizedSubmenu)>,
    mut close_entries: Query<&mut Entry, (With<HideWindowsMenuEntry>, Without<CommandMenuEntry>)>,
    mut command_entries: Query<(&mut Entry, &CommandMenuEntry), Without<HideWindowsMenuEntry>>,
    definitions: Query<&CommandDefinition>,
) {
    let Some(resolved) = resolved_locale else {
        return;
    };
    if !resolved.is_changed() && state.locale == resolved.0 {
        return;
    }
    let locale = resolved.0.clone();
    for (mut submenu, localized) in &mut submenus {
        submenu.set_title(locale.translate(localized.0));
    }
    let close_label = close_product_label(&locale);
    for mut entry in &mut close_entries {
        entry.set_label(close_label.clone());
    }
    for (mut entry, command_entry) in &mut command_entries {
        if let Ok(definition) = definitions.get(command_entry.0) {
            entry.set_label(localized_command_leaf(definition, &locale));
        }
    }
    state.locale = locale;
}
