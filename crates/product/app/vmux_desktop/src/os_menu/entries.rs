use std::collections::HashMap;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_command::{BindCommands, CommandDefinition, CommandDefinitionOps, CommandShortcutsOps};
use vmux_layout::settings::ResolvedLocale;
use vmux_menu::{About, Entry, MenuBar, Predefined, Separator, Submenu};
use vmux_setting::SettingsLoadSet;
use vmux_ui::i18n::{DEFAULT_LOCALE, Locale, TranslationValue};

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
pub(super) struct LocalizedSubmenu(&'static str);

struct MenuLabels<'a>(&'a OsMenuState);

impl MenuLabels<'_> {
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

    fn close_product_label(&self) -> String {
        self.0.locale.translate_with(
            "menu-close-product",
            &[(
                "product",
                TranslationValue::String(vmux_profile::Product::name()),
            )],
        )
    }

    fn localized_command_leaf(&self, definition: &CommandDefinition) -> String {
        let localized = CommandDefinitionOps(definition).localized_name(self.0.locale.as_str());
        localized
            .rsplit(" > ")
            .next()
            .unwrap_or(&localized)
            .to_string()
    }
}

#[derive(SystemParam)]
struct MenuSpawner<'w, 's> {
    commands: Commands<'w, 's>,
}

impl MenuSpawner<'_, '_> {
    fn spawn_application_menu(&mut self, bar: Entity, state: &OsMenuState) {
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
                        Entry::new(MenuLabels(state).close_product_label(), true)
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
            Entry::new(state.locale.translate("tray-quit"), true)
                .with_id("app_force_quit")
                .with_accelerator("alt+super+q"),
            QuitAppMenuEntry,
            ChildOf(app_menu),
        ));
        #[cfg(not(feature = "tray"))]
        let _ = app_menu;
    }

    fn spawn_command_menus(
        &mut self,
        bar: Entity,
        state: &OsMenuState,
        definitions: &Query<(Entity, &CommandDefinition)>,
        english: &Locale,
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
                    let message_id = MenuLabels::message_id(segment, english);
                    let title = message_id
                        .map(|id| state.locale.translate(id))
                        .unwrap_or_else(|| segment.to_string());
                    let entity = self
                        .commands
                        .spawn((Submenu::new(title), ChildOf(parent)))
                        .id();
                    if let Some(id) = message_id {
                        self.commands.entity(entity).insert(LocalizedSubmenu(id));
                    }
                    submenus.insert(key, entity);
                    entity
                };
            }
            if !has_group {
                continue;
            }
            let mut entry = Entry::new(MenuLabels(state).localized_command_leaf(definition), true)
                .with_id(&definition.id);
            if let Some(accelerator) = CommandShortcutsOps(definition).native_menu_accelerator() {
                entry = entry.with_accelerator(accelerator);
            }
            self.commands
                .spawn((entry, CommandMenuEntry(command_entity), ChildOf(parent)));
        }
    }

    fn spawn_standard_edit_menu(&mut self, bar: Entity, state: &OsMenuState) {
        self.commands.spawn((
            Submenu::standard_edit(state.locale.translate("menu-edit")),
            LocalizedSubmenu("menu-edit"),
            ChildOf(bar),
        ));
    }
}

fn setup(
    mut spawner: MenuSpawner,
    definitions: Query<(Entity, &CommandDefinition)>,
    resolved_locale: Option<Res<ResolvedLocale>>,
    mut state: Single<&mut OsMenuState>,
) {
    let locale = resolved_locale
        .as_deref()
        .map(|resolved| resolved.0.clone())
        .unwrap_or_else(Locale::preferred);
    let english = Locale::from(DEFAULT_LOCALE);
    state.locale = locale;

    let bar = spawner
        .commands
        .spawn((Name::new("Application menu bar"), MenuBar))
        .id();
    spawner.spawn_application_menu(bar, &state);
    spawner.spawn_command_menus(bar, &state, &definitions, &english);
    spawner.spawn_standard_edit_menu(bar, &state);
}

fn sync_locale(
    resolved_locale: Option<Res<ResolvedLocale>>,
    mut state: Single<&mut OsMenuState>,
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
    if !resolved.is_changed() && state.locale == resolved.0 {
        return;
    }
    state.locale = resolved.0.clone();
    let labels = MenuLabels(&state);
    for (mut submenu, localized) in &mut submenus {
        submenu.title = state.locale.translate(localized.0);
    }
    let close_label = labels.close_product_label();
    for mut entry in &mut close_entries {
        entry.label.clone_from(&close_label);
    }
    #[cfg(feature = "tray")]
    {
        let quit_label = state.locale.translate("tray-quit");
        for mut entry in &mut quit_entries {
            entry.label.clone_from(&quit_label);
        }
    }
    for (mut entry, command_entry) in &mut command_entries {
        if let Ok(definition) = definitions.get(command_entry.0) {
            entry.label = labels.localized_command_leaf(definition);
        }
    }
}
