use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_command::{
    BindCommands, CommandDefinition, LocalizedCommandName, MenuResolver, MenuSurface,
    ResolvedLocale, ResolvedMenuItemKind,
};
use vmux_i18n::{Locale, TranslationValue};
use vmux_setting::SettingsLoadSet;
use vmux_window::menu::{About, Entry, MenuBar, Predefined, Separator, Submenu};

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
                            ..Default::default()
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

fn setup(mut commands: Commands, resolver: MenuResolver, mut menu_state: Single<&mut OsMenuState>) {
    let locale = resolver.resolved_locale();
    menu_state.locale = locale.clone();

    let bar = commands
        .spawn((Name::new("Application menu bar"), MenuBar))
        .id();
    commands.queue(SpawnApplicationMenu {
        bar,
        locale: locale.clone(),
    });

    let resolved = resolver.resolve(MenuSurface::NativeBar, "", None, Some(&locale));
    let mut entities: Vec<Entity> = Vec::with_capacity(resolved.items.len());
    for item in &resolved.items {
        let parent = item
            .parent
            .and_then(|index| entities.get(index).copied())
            .unwrap_or(bar);
        let entity = match item.kind {
            ResolvedMenuItemKind::Separator => commands.spawn((Separator, ChildOf(parent))).id(),
            ResolvedMenuItemKind::Submenu => {
                let mut submenu = commands.spawn((Submenu::new(&item.label), ChildOf(parent)));
                if let Some(id) = &item.message_id {
                    submenu.insert(LocalizedSubmenu(id.clone()));
                }
                submenu.id()
            }
            ResolvedMenuItemKind::Command => {
                let mut entry = Entry::new(&item.label, item.enabled).with_id(&item.command_id);
                if let Some(accelerator) = &item.accelerator {
                    entry = entry.with_accelerator(accelerator);
                }
                let mut spawned = commands.spawn((entry, ChildOf(parent)));
                if let Some(command_entity) = resolver.command_entity(&item.command_id) {
                    spawned.insert(CommandMenuEntry(command_entity));
                }
                spawned.id()
            }
        };
        entities.push(entity);
    }

    commands.spawn((
        Submenu::standard_edit(locale.translate("menu-edit")),
        LocalizedSubmenu("menu-edit".to_string()),
        ChildOf(bar),
    ));
}

fn sync_locale(
    resolved_locales: Query<Ref<ResolvedLocale>>,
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
    let Some(resolved) = resolved_locales.iter().next() else {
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
