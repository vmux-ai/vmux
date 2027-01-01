use vmux_api::json::JsonValue;
use vmux_api::protocol::AgentCommandTool;
use vmux_api::{JsonSchema, JsonSchemaType};
use vmux_i18n::{Locale, LocalizedText};

use crate::manifest;

use super::definition::{CommandDefinition, CommandMcp, CommandShortcut, CommandToolbar};
use super::shortcut::{Binding, KeyCombo, Shortcut, When};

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
        Self {
            description: mcp.description,
            input_schema: mcp
                .input_schema
                .unwrap_or_else(|| JsonSchema::from(JsonSchemaType::Object)),
            allow_agent: mcp.allow_agent,
        }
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

impl TryFrom<&CommandDefinition> for AgentCommandTool {
    type Error = ();

    fn try_from(definition: &CommandDefinition) -> Result<Self, Self::Error> {
        let mcp = definition.mcp.as_ref().ok_or(())?;
        Ok(Self {
            name: definition.id.clone(),
            description: mcp.description.clone(),
            input_schema: JsonValue::from(serde_json::Value::from(&mcp.input_schema)),
        })
    }
}

impl From<&CommandDefinition> for String {
    fn from(definition: &CommandDefinition) -> Self {
        format!("{} > {}", definition.group, definition.label)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalizedCommandName(pub String);

impl From<(&CommandDefinition, &str)> for LocalizedCommandName {
    fn from((definition, locale): (&CommandDefinition, &str)) -> Self {
        let locale = Locale::from(locale);
        let message_id = format!("command-{}", definition.id.replace('_', "-"));
        let translated = String::from(LocalizedText(&locale, &message_id));
        if translated == message_id {
            return Self(String::from(definition));
        }
        let mut segments = translated
            .split(" > ")
            .map(str::to_string)
            .collect::<Vec<_>>();
        let group_count = definition.group.split(" > ").count();
        if segments.len() <= group_count {
            return Self(translated);
        }
        for (index, group) in definition.group.split(" > ").enumerate() {
            let prefix = if index == 0 { "menu" } else { "command-group" };
            let kebab = group
                .split_whitespace()
                .map(str::to_ascii_lowercase)
                .collect::<Vec<_>>()
                .join("-");
            let group_id = format!("{prefix}-{kebab}");
            let localized = String::from(LocalizedText(&locale, &group_id));
            if localized != group_id {
                segments[index] = localized;
            }
        }
        Self(segments.join(" > "))
    }
}

impl From<&CommandDefinition> for Vec<Binding> {
    fn from(definition: &CommandDefinition) -> Self {
        let mut bindings = Vec::new();
        for shortcut_def in &definition.shortcuts {
            let shortcut = if shortcut_def.chord {
                let Some((prefix, second)) = shortcut_def.key.split_once(',') else {
                    continue;
                };
                let (Ok(prefix), Ok(second)) = (
                    prefix.trim().parse::<KeyCombo>(),
                    second.trim().parse::<KeyCombo>(),
                ) else {
                    continue;
                };
                Shortcut::Chord(prefix, second)
            } else {
                let Ok(combo) = shortcut_def.key.parse::<KeyCombo>() else {
                    continue;
                };
                Shortcut::Direct(combo)
            };
            bindings.push(Binding {
                shortcut,
                command: definition.id.to_string(),
                when: shortcut_def
                    .when
                    .as_deref()
                    .and_then(|text| When::try_from(text).ok()),
                repeatable: shortcut_def.repeatable,
            });
        }
        if let Some(accelerator) = &definition.accelerator
            && let Ok(combo) = accelerator.parse::<KeyCombo>()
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
        bindings
    }
}
