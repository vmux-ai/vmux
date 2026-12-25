use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::prelude::{Component, Entity, Message, Resource};
use vmux_i18n::Locale;

pub use plugin::{CommandMenuPlugin, MenuResolver};

use super::definition::CommandDefinition;
use super::shortcut::{KeyContext, KeymapTable, When};

mod plugin;
mod resolve;
#[cfg(test)]
mod tests;
mod tree;

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
pub enum MenuSurface {
    NativeBar,
    #[default]
    ContextMenu,
    CommandPalette,
    Tray,
}

#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
pub struct MenuSection {
    pub group: String,
    pub order: i32,
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandContext {
    pub keys: BTreeSet<String>,
    pub disabled_commands: BTreeSet<String>,
    pub checked_commands: BTreeMap<String, bool>,
}

impl From<&KeyContext> for CommandContext {
    fn from(context: &KeyContext) -> Self {
        Self {
            keys: context.0.clone(),
            disabled_commands: BTreeSet::new(),
            checked_commands: BTreeMap::new(),
        }
    }
}

impl FromIterator<String> for CommandContext {
    fn from_iter<I: IntoIterator<Item = String>>(keys: I) -> Self {
        Self {
            keys: keys.into_iter().collect(),
            disabled_commands: BTreeSet::new(),
            checked_commands: BTreeMap::new(),
        }
    }
}

impl<'a> FromIterator<&'a str> for CommandContext {
    fn from_iter<I: IntoIterator<Item = &'a str>>(keys: I) -> Self {
        Self {
            keys: keys.into_iter().map(str::to_string).collect(),
            disabled_commands: BTreeSet::new(),
            checked_commands: BTreeMap::new(),
        }
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuContribution {
    pub surface: MenuSurface,
    pub scope: String,
    pub command_id: String,
    pub path: Vec<String>,
    pub path_message_ids: Vec<String>,
    pub section: MenuSection,
    pub order: i32,
    pub label_override: Option<String>,
    pub icon_override: Option<vmux_api::BuiltinIcon>,
    pub when: Option<When>,
    pub disabled_when: Option<When>,
    pub checked_when: Option<When>,
    pub checkable: bool,
}

impl TryFrom<(&CommandDefinition, MenuSurface)> for MenuContribution {
    type Error = ();

    fn try_from((definition, surface): (&CommandDefinition, MenuSurface)) -> Result<Self, ()> {
        let path: Vec<String> = definition
            .group
            .split(" > ")
            .filter(|segment| !segment.is_empty())
            .map(str::to_string)
            .collect();
        match surface {
            MenuSurface::NativeBar => {
                if definition.hidden || !definition.native_menu || path.is_empty() {
                    return Err(());
                }
            }
            MenuSurface::CommandPalette => {
                if definition.hidden {
                    return Err(());
                }
            }
            MenuSurface::ContextMenu | MenuSurface::Tray => {}
        }
        Ok(Self {
            surface,
            scope: String::new(),
            command_id: definition.id.clone(),
            path: if surface == MenuSurface::NativeBar {
                path
            } else {
                Vec::new()
            },
            path_message_ids: if surface == MenuSurface::NativeBar {
                definition.group_message_ids.clone()
            } else {
                Vec::new()
            },
            section: MenuSection::default(),
            order: 0,
            label_override: None,
            icon_override: definition.toolbar.map(|toolbar| toolbar.icon),
            when: None,
            disabled_when: None,
            checked_when: None,
            checkable: false,
        })
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct MenuTarget {
    pub surface: MenuSurface,
    pub scope: String,
    pub include_default_definitions: bool,
}

impl Default for MenuTarget {
    fn default() -> Self {
        Self {
            surface: MenuSurface::ContextMenu,
            scope: String::new(),
            include_default_definitions: false,
        }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct MenuCommandSelected {
    pub caller: Entity,
    pub command_id: String,
    pub surface: MenuSurface,
    pub scope: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ResolvedMenuItemKind {
    Command,
    Submenu,
    Separator,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ResolvedMenuItem {
    pub kind: ResolvedMenuItemKind,
    pub parent: Option<usize>,
    pub command_id: String,
    pub label: String,
    pub full_label: String,
    pub message_id: Option<String>,
    pub accelerator: Option<String>,
    pub shortcut_label: String,
    pub icon: Option<vmux_api::BuiltinIcon>,
    pub enabled: bool,
    pub checked: Option<bool>,
    pub section: String,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ResolvedMenu {
    pub surface: Option<MenuSurface>,
    pub scope: String,
    pub items: Vec<ResolvedMenuItem>,
}

pub struct MenuResolveInput<'a> {
    pub surface: MenuSurface,
    pub scope: &'a str,
    pub definitions: &'a [&'a CommandDefinition],
    pub contributions: &'a [&'a MenuContribution],
    pub keymap: Option<&'a KeymapTable>,
    pub context: &'a CommandContext,
    pub locale: &'a Locale,
    pub include_default_definitions: bool,
    pub excluded_command_ids: &'a [&'a str],
}
