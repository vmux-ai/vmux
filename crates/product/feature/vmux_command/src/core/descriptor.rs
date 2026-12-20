use bevy_ecs::prelude::*;
use tracing::warn;
use vmux_api::JsonSchema;
use vmux_api::json::JsonValue;
use vmux_api::protocol::AgentCommandTool;
use vmux_ecs::JsonArguments;
use vmux_feature::manifest::{self, FeatureManifest};
use vmux_ui::i18n::Locale;

use super::definition::{
    CommandDefinition, CommandInvocation, CommandMcp, CommandMessage, CommandShortcut,
    CommandToolbar,
};
use super::shortcut::{Binding, KeyCombo, Keymap, KeymapMut, Shortcut, Source, When};

impl From<manifest::Shortcut> for CommandShortcut {
    fn from(shortcut: manifest::Shortcut) -> Self {
        let (chord, key) = match shortcut.shortcut {
            manifest::ShortcutKind::Direct(value) => (false, value),
            manifest::ShortcutKind::Chord(value) => (true, value),
        };
        Self {
            chord,
            key,
            when: shortcut.when,
            repeatable: shortcut.repeatable,
        }
    }
}

impl From<manifest::CommandMcp> for CommandMcp {
    fn from(mcp: manifest::CommandMcp) -> Self {
        let definition = Self::new(
            mcp.description,
            mcp.input_schema.unwrap_or_else(JsonSchema::object),
        );
        if mcp.allow_agent {
            return definition.allow_agent();
        }
        definition
    }
}

impl CommandMcp {
    pub fn new(description: impl Into<String>, input_schema: JsonSchema) -> Self {
        Self {
            description: description.into(),
            input_schema,
            allow_agent: false,
        }
    }

    pub fn allow_agent(mut self) -> Self {
        self.allow_agent = true;
        self
    }
}

impl From<manifest::Command> for CommandDefinition {
    fn from(command: manifest::Command) -> Self {
        Self {
            id: command.id,
            aliases: command.aliases,
            label: command.label,
            group: command.group,
            group_message_ids: command.group_message_ids,
            accelerator: command.accelerator,
            hidden: command.hidden,
            native_menu: command.native_menu,
            shortcut_label: command.shortcut_label,
            shortcuts: command.shortcuts.into_iter().map(Into::into).collect(),
            toolbar: command.toolbar.map(|toolbar| CommandToolbar {
                icon: toolbar.icon,
                rank: toolbar.rank,
            }),
            mcp: command.mcp.map(Into::into),
        }
    }
}

impl CommandDefinition {
    pub fn new(id: impl Into<String>, label: impl Into<String>, group: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            aliases: Vec::new(),
            label: label.into(),
            group: group.into(),
            group_message_ids: Vec::new(),
            accelerator: None,
            hidden: false,
            native_menu: true,
            shortcut_label: None,
            shortcuts: Vec::new(),
            toolbar: None,
            mcp: None,
        }
    }

    pub fn alias(mut self, alias: impl Into<String>) -> Self {
        self.aliases.push(alias.into());
        self
    }

    pub fn message<T>(self) -> (Self, CommandMessage)
    where
        T: Message + for<'a> TryFrom<&'a CommandInvocation>,
    {
        (self, CommandMessage::of::<T>())
    }

    pub fn mcp(mut self, definition: CommandMcp) -> Self {
        self.mcp = Some(definition);
        self
    }

    pub fn expose_to_mcp(mut self) -> Self {
        self.mcp = Some(CommandMcp::new(self.label.clone(), JsonSchema::object()));
        self
    }

    pub fn allow_agent(mut self) -> Self {
        let mcp = self
            .mcp
            .as_mut()
            .expect("agent access requires an MCP command definition");
        mcp.allow_agent = true;
        self
    }

    pub fn accelerator(mut self, accelerator: impl Into<String>) -> Self {
        self.accelerator = Some(accelerator.into());
        self
    }

    pub fn hidden(mut self) -> Self {
        self.hidden = true;
        self
    }

    pub fn native_menu(mut self, native_menu: bool) -> Self {
        self.native_menu = native_menu;
        self
    }

    pub fn with_shortcut_label(mut self, shortcut_label: impl Into<String>) -> Self {
        self.shortcut_label = Some(shortcut_label.into());
        self
    }

    pub fn direct(self, shortcut: impl Into<String>) -> Self {
        self.direct_when(shortcut, None::<String>)
    }

    pub fn direct_when(
        mut self,
        shortcut: impl Into<String>,
        when: Option<impl Into<String>>,
    ) -> Self {
        self.shortcuts.push(CommandShortcut {
            chord: false,
            key: shortcut.into(),
            when: when.map(Into::into),
            repeatable: false,
        });
        self
    }

    pub fn chord(self, shortcut: impl Into<String>) -> Self {
        self.chord_when(shortcut, None::<String>)
    }

    pub fn chord_when(
        mut self,
        shortcut: impl Into<String>,
        when: Option<impl Into<String>>,
    ) -> Self {
        self.shortcuts.push(CommandShortcut {
            chord: true,
            key: shortcut.into(),
            when: when.map(Into::into),
            repeatable: false,
        });
        self
    }
}

pub struct CommandDefinitionOps<'a>(pub &'a CommandDefinition);

impl CommandDefinitionOps<'_> {
    pub fn agent_tool(&self) -> Option<AgentCommandTool> {
        let mcp = self.0.mcp.as_ref()?;
        Some(AgentCommandTool {
            name: self.0.id.clone(),
            description: mcp.description.clone(),
            input_schema: JsonValue::from(mcp.input_schema.to_json()),
        })
    }

    pub fn matches(&self, id: &str) -> bool {
        self.0.id == id || self.0.aliases.iter().any(|alias| alias == id)
    }

    pub fn user_invocation(
        &self,
        caller: Entity,
        arguments: serde_json::Value,
    ) -> Result<CommandInvocation, String> {
        self.validated_invocation(caller, arguments, false)
    }

    pub fn agent_invocation(
        &self,
        caller: Entity,
        arguments: serde_json::Value,
    ) -> Result<CommandInvocation, String> {
        self.validated_invocation(caller, arguments, true)
    }

    fn validated_invocation(
        &self,
        caller: Entity,
        arguments: serde_json::Value,
        require_agent_access: bool,
    ) -> Result<CommandInvocation, String> {
        let Some(mcp) = &self.0.mcp else {
            return Err(format!("unknown app command: {}", self.0.id));
        };
        if require_agent_access && !mcp.allow_agent {
            return Err("focus-changing app command is disabled for agents".to_string());
        }
        self.validate_arguments(&arguments)?;
        Ok(CommandInvocation::new(caller, &self.0.id).with_arguments(arguments))
    }

    fn validate_arguments(&self, arguments: &serde_json::Value) -> Result<(), String> {
        let Some(mcp) = &self.0.mcp else {
            return Err(format!("unknown app command: {}", self.0.id));
        };
        mcp.input_schema
            .validate_value(arguments)
            .map_err(|error| format!("{}: invalid arguments: {error}", self.0.id))
    }

    pub fn command_bar_name(&self) -> String {
        format!("{} > {}", self.0.group, self.0.label)
    }

    pub fn localized_name(&self, locale: &str) -> String {
        let locale = Locale::from(locale);
        let message_id = format!("command-{}", self.0.id.replace('_', "-"));
        let translated = locale.translate(&message_id);
        if translated == message_id {
            return self.command_bar_name();
        }
        let mut segments = translated
            .split(" > ")
            .map(str::to_string)
            .collect::<Vec<_>>();
        let group_count = self.0.group.split(" > ").count();
        if segments.len() <= group_count {
            return translated;
        }
        for (index, group) in self.0.group.split(" > ").enumerate() {
            let prefix = if index == 0 { "menu" } else { "command-group" };
            let group_id = format!("{prefix}-{}", Self::kebab_case(group));
            let localized = locale.translate(&group_id);
            if localized != group_id {
                segments[index] = localized;
            }
        }
        segments.join(" > ")
    }

    fn kebab_case(value: &str) -> String {
        value
            .split_whitespace()
            .map(str::to_ascii_lowercase)
            .collect::<Vec<_>>()
            .join("-")
    }
}

pub struct CommandGroupId(pub String);

impl CommandGroupId {
    pub fn resolve(
        index: usize,
        segment: &str,
        explicit: &[String],
        locale: &Locale,
    ) -> Option<Self> {
        if let Some(id) = explicit
            .get(index)
            .map(String::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
        {
            return Some(Self(id.to_string()));
        }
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
        if locale.translate(&primary) != primary {
            return Some(Self(primary));
        }
        if index > 0 {
            let fallback = format!("menu-{kebab}");
            if locale.translate(&fallback) != fallback {
                return Some(Self(fallback));
            }
        }
        None
    }
}

struct CommandBindings(Vec<Binding>);

impl From<&CommandDefinition> for CommandBindings {
    fn from(definition: &CommandDefinition) -> Self {
        let mut bindings = Vec::new();
        for shortcut_def in &definition.shortcuts {
            let shortcut = if shortcut_def.chord {
                let Some((prefix, second)) = shortcut_def.key.split_once(',') else {
                    continue;
                };
                let (Some(prefix), Some(second)) = (
                    KeyCombo::parse(prefix.trim()),
                    KeyCombo::parse(second.trim()),
                ) else {
                    continue;
                };
                Shortcut::Chord(prefix, second)
            } else {
                let Some(combo) = KeyCombo::parse(&shortcut_def.key) else {
                    continue;
                };
                Shortcut::Direct(combo)
            };
            bindings.push(Binding {
                shortcut,
                command: definition.id.to_string(),
                when: shortcut_def.when.as_deref().and_then(When::parse),
                repeatable: shortcut_def.repeatable,
            });
        }
        if let Some(accelerator) = &definition.accelerator
            && let Some(combo) = KeyCombo::parse(accelerator)
        {
            let shortcut = Shortcut::Direct(combo);
            if !bindings.iter().any(|binding| binding.shortcut == shortcut) {
                bindings.push(Binding {
                    shortcut,
                    command: definition.id.to_string(),
                    when: None,
                    repeatable: false,
                });
            }
        }
        Self(bindings)
    }
}

pub struct CommandShortcutsOps<'a>(pub &'a CommandDefinition);

impl CommandShortcutsOps<'_> {
    pub fn from_manifest(
        manifest: &FeatureManifest,
    ) -> impl Iterator<Item = CommandDefinition> + '_ {
        manifest
            .commands
            .iter()
            .cloned()
            .map(CommandDefinition::from)
    }

    pub fn shortcut_label(&self) -> String {
        if let Some(label) = &self.0.shortcut_label {
            return label.clone();
        }
        self.bindings()
            .into_iter()
            .next()
            .map(|binding| binding.shortcut.display())
            .unwrap_or_default()
    }

    pub fn bindings(&self) -> Vec<Binding> {
        CommandBindings::from(self.0).0
    }

    pub fn default_shortcuts(definitions: &[CommandDefinition]) -> Vec<Binding> {
        let mut bindings = Vec::new();
        for definition in definitions {
            bindings.extend(CommandShortcutsOps(definition).bindings());
        }
        bindings
    }

    pub fn extend_keymap(definitions: &[CommandDefinition], keymap: &mut Keymap) {
        for definition in definitions {
            KeymapMut(keymap).register(
                std::iter::once(definition.id.as_str())
                    .chain(definition.aliases.iter().map(String::as_str)),
            );
        }
        KeymapMut(keymap).extend(Source::Default, Self::default_shortcuts(definitions));
    }

    pub fn native_menu_accelerator(&self) -> Option<&str> {
        self.0.accelerator.as_deref().or_else(|| {
            self.0.shortcuts.iter().find_map(|shortcut| {
                if shortcut.when.is_some() || shortcut.chord {
                    return None;
                }
                Some(shortcut.key.as_str())
            })
        })
    }
}

impl CommandMessage {
    pub(super) fn of<T>() -> Self
    where
        T: Message + for<'a> TryFrom<&'a CommandInvocation>,
    {
        Self(|invocation, commands| {
            let Ok(message) = T::try_from(invocation) else {
                warn!(command = %invocation.id, "command message rejected its registered definition");
                return;
            };
            commands.write_message(message);
        })
    }
}

impl CommandInvocation {
    pub fn new(caller: Entity, id: impl Into<String>) -> Self {
        Self {
            caller,
            id: id.into(),
            arguments: JsonArguments(serde_json::json!({})),
        }
    }

    pub fn with_arguments(mut self, arguments: serde_json::Value) -> Self {
        self.arguments = JsonArguments(arguments);
        self
    }
}

pub struct CommandArguments<'a>(pub &'a CommandInvocation);

impl CommandArguments<'_> {
    pub fn get<T: serde::de::DeserializeOwned>(&self, name: &str) -> Option<T> {
        serde_json::from_value(self.0.arguments.0.get(name)?.clone()).ok()
    }
}
