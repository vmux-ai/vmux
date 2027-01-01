use std::collections::HashMap;
use std::sync::Arc;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_command::{BindCommands, CommandDefinition, LocalizedCommandName, ResolvedLocale};
use vmux_i18n::{FormattedText, Locale, LocalizedText, TranslationValue};
use vmux_manifest::manifest::{
    FeatureManifest, MenuBarItem, MenuBarLeaf, MenuBarPredefined, MenuBarSection,
};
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
pub(super) struct LocalizedSubmenu {
    message_id: String,
    fallback: String,
}

struct CompactAppTitle(String);

impl From<()> for CompactAppTitle {
    fn from((): ()) -> Self {
        let product = vmux_profile::Product::NAME;
        let title = match env!("VMUX_BUILD_PROFILE") {
            "release" => product.to_string(),
            "dev" => format!("{product} Dev"),
            "local" => format!("{product} Local"),
            other => format!("{product} ({other})"),
        };
        Self(title)
    }
}

struct DesktopAboutMetadata(About);

impl From<()> for DesktopAboutMetadata {
    fn from((): ()) -> Self {
        let branch = env!("VMUX_GIT_BRANCH");
        let hash = env!("VMUX_GIT_HASH");
        let version = match env!("VMUX_BUILD_PROFILE") {
            "local" | "dev" if !branch.is_empty() => {
                format!("v{} ({hash}, {branch})", env!("CARGO_PKG_VERSION"))
            }
            "local" | "dev" => format!("v{} ({hash})", env!("CARGO_PKG_VERSION")),
            _ => format!("v{}", env!("CARGO_PKG_VERSION")),
        };
        Self(About {
            name: Some(CompactAppTitle::from(()).0),
            version: Some(version),
            copyright: Some(String::new()),
            ..Default::default()
        })
    }
}

struct SubmenuTitle(String);

impl From<(&Locale, Option<&str>, &str)> for SubmenuTitle {
    fn from((locale, label_id, fallback): (&Locale, Option<&str>, &str)) -> Self {
        let Some(message_id) = label_id else {
            return Self(fallback.to_string());
        };
        let translated = String::from(LocalizedText(locale, message_id));
        if translated == message_id {
            Self(fallback.to_string())
        } else {
            Self(translated)
        }
    }
}

struct PredefinedMenuKind(Predefined);

impl From<MenuBarPredefined> for PredefinedMenuKind {
    fn from(kind: MenuBarPredefined) -> Self {
        let mapped = match kind {
            MenuBarPredefined::About => Predefined::About,
            MenuBarPredefined::Services => Predefined::Services,
            MenuBarPredefined::Hide => Predefined::Hide,
            MenuBarPredefined::HideOthers => Predefined::HideOthers,
            MenuBarPredefined::ShowAll => Predefined::ShowAll,
            MenuBarPredefined::Minimize => Predefined::Minimize,
            MenuBarPredefined::Zoom => Predefined::Maximize,
            MenuBarPredefined::FullScreen => Predefined::Fullscreen,
            MenuBarPredefined::BringAllToFront => Predefined::BringAllToFront,
        };
        Self(mapped)
    }
}

#[derive(Clone)]
struct ResolvedCommandSpec {
    entity: Entity,
    id: String,
    label: String,
    accelerator: Option<String>,
}

impl From<(Entity, &CommandDefinition, &Locale)> for ResolvedCommandSpec {
    fn from((entity, definition, locale): (Entity, &CommandDefinition, &Locale)) -> Self {
        let full_name = LocalizedCommandName::from((definition, locale.as_ref())).0;
        let label = full_name
            .rsplit(" > ")
            .next()
            .unwrap_or(&full_name)
            .to_string();
        let accelerator = definition.accelerator.clone().or_else(|| {
            definition
                .shortcuts
                .iter()
                .find(|shortcut| shortcut.when.is_none() && !shortcut.chord)
                .map(|shortcut| shortcut.key.clone())
        });
        Self {
            entity,
            id: definition.id.clone(),
            label,
            accelerator,
        }
    }
}

struct SpawnLeafEntry {
    parent: Entity,
    leaf: MenuBarLeaf,
    locale: Locale,
    commands: Arc<HashMap<String, ResolvedCommandSpec>>,
}

impl Command for SpawnLeafEntry {
    type Out = ();

    fn apply(self, world: &mut World) {
        match self.leaf {
            MenuBarLeaf::Separator => {}
            MenuBarLeaf::Command(id) => {
                let Some(spec) = self.commands.get(&id) else {
                    return;
                };
                let entry = Entry {
                    id: Some(spec.id.clone()),
                    label: spec.label.clone(),
                    enabled: true,
                    accelerator: spec.accelerator.clone(),
                };
                world.spawn((entry, CommandMenuEntry(spec.entity), ChildOf(self.parent)));
            }
            MenuBarLeaf::Predefined(kind) => {
                let predefined = PredefinedMenuKind::from(kind).0;
                if predefined == Predefined::About {
                    world.spawn((
                        predefined,
                        DesktopAboutMetadata::from(()).0,
                        ChildOf(self.parent),
                    ));
                } else {
                    world.spawn((predefined, ChildOf(self.parent)));
                }
            }
            MenuBarLeaf::CloseApp => {
                let close_label = String::from(FormattedText(
                    &self.locale,
                    "menu-close-product",
                    &[(
                        "product",
                        TranslationValue::String(vmux_profile::Product::NAME),
                    )],
                ));
                world.spawn((
                    Name::new("Close Vmux menu item"),
                    Entry {
                        id: Some("app_quit".into()),
                        label: close_label,
                        enabled: true,
                        accelerator: Some("super+q".into()),
                    },
                    HideWindowsMenuEntry,
                    ChildOf(self.parent),
                ));
            }
            MenuBarLeaf::QuitApp => {
                #[cfg(feature = "tray")]
                world.spawn((
                    Name::new("Quit Vmux menu item"),
                    Entry {
                        id: Some("app_force_quit".into()),
                        label: String::from(LocalizedText(&self.locale, "tray-quit")),
                        enabled: true,
                        accelerator: Some("alt+super+q".into()),
                    },
                    QuitAppMenuEntry,
                    ChildOf(self.parent),
                ));
            }
        }
    }
}

struct SpawnLeafList {
    parent: Entity,
    items: Vec<MenuBarLeaf>,
    locale: Locale,
    commands: Arc<HashMap<String, ResolvedCommandSpec>>,
}

impl Command for SpawnLeafList {
    type Out = ();

    fn apply(self, world: &mut World) {
        let mut has_any = false;
        let mut pending_separator = false;
        for leaf in self.items {
            if matches!(leaf, MenuBarLeaf::Separator) {
                if has_any {
                    pending_separator = true;
                }
                continue;
            }
            let spawnable = match &leaf {
                MenuBarLeaf::Command(id) => self.commands.contains_key(id),
                MenuBarLeaf::QuitApp => cfg!(feature = "tray"),
                MenuBarLeaf::Predefined(_) | MenuBarLeaf::CloseApp => true,
                MenuBarLeaf::Separator => false,
            };
            if !spawnable {
                continue;
            }
            if pending_separator {
                world.spawn((Separator, ChildOf(self.parent)));
                pending_separator = false;
            }
            SpawnLeafEntry {
                parent: self.parent,
                leaf,
                locale: self.locale.clone(),
                commands: Arc::clone(&self.commands),
            }
            .apply(world);
            has_any = true;
        }
    }
}

struct SpawnSectionItems {
    parent: Entity,
    items: Vec<MenuBarItem>,
    locale: Locale,
    commands: Arc<HashMap<String, ResolvedCommandSpec>>,
}

impl Command for SpawnSectionItems {
    type Out = ();

    fn apply(self, world: &mut World) {
        let mut has_any = false;
        let mut pending_separator = false;
        for item in self.items {
            match item {
                MenuBarItem::Separator => {
                    if has_any {
                        pending_separator = true;
                    }
                }
                MenuBarItem::Submenu {
                    label,
                    label_id,
                    items: nested,
                } => {
                    let any_nested = nested.iter().any(|leaf| match leaf {
                        MenuBarLeaf::Command(id) => self.commands.contains_key(id),
                        MenuBarLeaf::QuitApp => cfg!(feature = "tray"),
                        MenuBarLeaf::Predefined(_) | MenuBarLeaf::CloseApp => true,
                        MenuBarLeaf::Separator => false,
                    });
                    if !any_nested {
                        continue;
                    }
                    if pending_separator {
                        world.spawn((Separator, ChildOf(self.parent)));
                        pending_separator = false;
                    }
                    let title =
                        SubmenuTitle::from((&self.locale, label_id.as_deref(), label.as_str())).0;
                    let mut submenu = world.spawn((Submenu::from(title), ChildOf(self.parent)));
                    if let Some(message_id) = label_id {
                        submenu.insert(LocalizedSubmenu {
                            message_id,
                            fallback: label,
                        });
                    }
                    let submenu_entity = submenu.id();
                    SpawnLeafList {
                        parent: submenu_entity,
                        items: nested,
                        locale: self.locale.clone(),
                        commands: Arc::clone(&self.commands),
                    }
                    .apply(world);
                    has_any = true;
                }
                other => {
                    let leaf = match other {
                        MenuBarItem::Command(id) => MenuBarLeaf::Command(id),
                        MenuBarItem::Predefined(kind) => MenuBarLeaf::Predefined(kind),
                        MenuBarItem::CloseApp => MenuBarLeaf::CloseApp,
                        MenuBarItem::QuitApp => MenuBarLeaf::QuitApp,
                        MenuBarItem::Separator | MenuBarItem::Submenu { .. } => continue,
                    };
                    let spawnable = match &leaf {
                        MenuBarLeaf::Command(id) => self.commands.contains_key(id),
                        MenuBarLeaf::QuitApp => cfg!(feature = "tray"),
                        MenuBarLeaf::Predefined(_) | MenuBarLeaf::CloseApp => true,
                        MenuBarLeaf::Separator => false,
                    };
                    if !spawnable {
                        continue;
                    }
                    if pending_separator {
                        world.spawn((Separator, ChildOf(self.parent)));
                        pending_separator = false;
                    }
                    SpawnLeafEntry {
                        parent: self.parent,
                        leaf,
                        locale: self.locale.clone(),
                        commands: Arc::clone(&self.commands),
                    }
                    .apply(world);
                    has_any = true;
                }
            }
        }
    }
}

fn setup(
    mut commands: Commands,
    locales: Query<&ResolvedLocale>,
    manifests: Query<(&Name, &FeatureManifest)>,
    definitions: Query<(Entity, &CommandDefinition)>,
    mut menu_state: Single<&mut OsMenuState>,
) {
    let locale = locales
        .iter()
        .next()
        .map(|resolved| resolved.0.clone())
        .unwrap_or_default();
    menu_state.locale = locale.clone();

    let mut command_map: HashMap<String, ResolvedCommandSpec> = HashMap::new();
    for (entity, definition) in &definitions {
        let spec = ResolvedCommandSpec::from((entity, definition, &locale));
        for alias in &definition.aliases {
            command_map
                .entry(alias.clone())
                .or_insert_with(|| spec.clone());
        }
        command_map.insert(definition.id.clone(), spec);
    }
    let command_map = Arc::new(command_map);

    let mut declared: Vec<(&str, &[MenuBarSection])> = manifests
        .iter()
        .filter(|(_, manifest)| !manifest.menu_bar.is_empty())
        .map(|(name, manifest)| (name.as_str(), manifest.menu_bar.as_slice()))
        .collect();
    declared.sort_by_key(|(name, _)| *name);

    let bar = commands
        .spawn((Name::new("Application menu bar"), MenuBar))
        .id();

    for (_, sections) in declared {
        for section in sections {
            match section {
                MenuBarSection::App { items } => {
                    let app_menu = commands
                        .spawn((Submenu::from(CompactAppTitle::from(()).0), ChildOf(bar)))
                        .id();
                    commands.queue(SpawnSectionItems {
                        parent: app_menu,
                        items: items.clone(),
                        locale: locale.clone(),
                        commands: Arc::clone(&command_map),
                    });
                }
                MenuBarSection::StandardEdit { label, label_id } => {
                    let title =
                        SubmenuTitle::from((&locale, label_id.as_deref(), label.as_str())).0;
                    let mut edit = commands.spawn((
                        Submenu::from(title),
                        children![
                            Predefined::Undo,
                            Predefined::Redo,
                            Separator,
                            Predefined::Cut,
                            Predefined::Copy,
                            Predefined::Paste,
                            Predefined::SelectAll,
                        ],
                        ChildOf(bar),
                    ));
                    if let Some(message_id) = label_id {
                        edit.insert(LocalizedSubmenu {
                            message_id: message_id.clone(),
                            fallback: label.clone(),
                        });
                    }
                }
                MenuBarSection::Submenu {
                    label,
                    label_id,
                    items,
                } => {
                    let title =
                        SubmenuTitle::from((&locale, label_id.as_deref(), label.as_str())).0;
                    let mut submenu = commands.spawn((Submenu::from(title), ChildOf(bar)));
                    if let Some(message_id) = label_id {
                        submenu.insert(LocalizedSubmenu {
                            message_id: message_id.clone(),
                            fallback: label.clone(),
                        });
                    }
                    let submenu_entity = submenu.id();
                    commands.queue(SpawnSectionItems {
                        parent: submenu_entity,
                        items: items.clone(),
                        locale: locale.clone(),
                        commands: Arc::clone(&command_map),
                    });
                }
            }
        }
    }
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
    for (mut submenu, localized) in &mut submenus {
        submenu.title = SubmenuTitle::from((
            &menu_state.locale,
            Some(localized.message_id.as_str()),
            localized.fallback.as_str(),
        ))
        .0;
    }
    let close_label = String::from(FormattedText(
        &menu_state.locale,
        "menu-close-product",
        &[(
            "product",
            TranslationValue::String(vmux_profile::Product::NAME),
        )],
    ));
    for mut entry in &mut close_entries {
        entry.label.clone_from(&close_label);
    }
    #[cfg(feature = "tray")]
    {
        let quit_label = String::from(LocalizedText(&menu_state.locale, "tray-quit"));
        for mut entry in &mut quit_entries {
            entry.label.clone_from(&quit_label);
        }
    }
    for (mut entry, command_entry) in &mut command_entries {
        if let Ok(definition) = definitions.get(command_entry.0) {
            let full_name = LocalizedCommandName::from((definition, menu_state.locale.as_ref())).0;
            entry.label = full_name
                .rsplit(" > ")
                .next()
                .unwrap_or(&full_name)
                .to_string();
        }
    }
}
