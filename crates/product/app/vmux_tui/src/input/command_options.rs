use std::path::PathBuf;

use bevy_ecs::prelude::{Entity, Query};
use serde_json::{Value, json};
use vmux_command::{CommandDefinition, CommandInvocation, Keymap};
use vmux_ecs::JsonArguments;
use vmux_setting::{SettingsDocument, SettingsPatch, SettingsPatchApplied, SettingsRegistry};
use vmux_shell::settings::LayoutSettings;

use crate::platform::PipeTargetValidated;
use crate::world::{BootConfig, LayoutProjection};

use super::command_parse::PromptPathResolver;

pub(crate) struct PipePaneCommand {
    pub(crate) invocation: CommandInvocation,
    pub(crate) notice: String,
}

impl TryFrom<(&LayoutProjection<'_, '_>, &BootConfig, Option<String>)> for PipePaneCommand {
    type Error = String;

    fn try_from(
        (projection, boot, path): (&LayoutProjection<'_, '_>, &BootConfig, Option<String>),
    ) -> Result<Self, Self::Error> {
        let Some(raw) = path else {
            return Ok(Self {
                invocation: CommandInvocation {
                    caller: Entity::PLACEHOLDER,
                    id: "pipe_pane".to_string(),
                    arguments: JsonArguments(json!({ "path": Value::Null })),
                },
                notice: "pipe-pane: toggled".to_string(),
            });
        };
        let active_dir = projection.active_project_dir(&boot.cwd);
        let resolved = PathBuf::from(PromptPathResolver(&active_dir, &raw));
        let _ = PipeTargetValidated::try_from(resolved.as_path())?;
        let resolved_str = resolved.to_string_lossy().into_owned();
        Ok(Self {
            invocation: CommandInvocation {
                caller: Entity::PLACEHOLDER,
                id: "pipe_pane".to_string(),
                arguments: JsonArguments(json!({ "path": resolved_str })),
            },
            notice: format!("pipe-pane: {}", resolved.display()),
        })
    }
}

pub(crate) struct KeyBindingsListing {
    pub(crate) notice: String,
}

impl
    From<(
        &Query<'_, '_, &'static Keymap>,
        &Query<'_, '_, &'static CommandDefinition>,
        &mut Vec<String>,
    )> for KeyBindingsListing
{
    fn from(
        (keymaps, definitions, buffers): (
            &Query<'_, '_, &'static Keymap>,
            &Query<'_, '_, &'static CommandDefinition>,
            &mut Vec<String>,
        ),
    ) -> Self {
        let mut rows = Vec::new();
        for keymap in keymaps {
            for (_, b) in &keymap.bindings {
                rows.push(format!("{} -> {}", b.shortcut, b.command));
            }
        }
        if rows.is_empty() {
            for def in definitions {
                for s in &def.shortcuts {
                    rows.push(format!("{} -> {}", s.key, def.id));
                }
            }
        }
        rows.sort();
        rows.dedup();
        if rows.is_empty() {
            return Self {
                notice: "No key bindings registered".to_string(),
            };
        }
        buffers.insert(0, rows.join("\n"));
        buffers.truncate(16);
        let preview = rows.iter().take(4).cloned().collect::<Vec<_>>().join(" · ");
        Self {
            notice: format!("keys ({}): {preview}", rows.len()),
        }
    }
}

pub(crate) struct CapturedPaneOutput(pub(crate) String);

impl TryFrom<(&LayoutProjection<'_, '_>, bool, &mut Vec<String>)> for CapturedPaneOutput {
    type Error = String;

    fn try_from(
        (projection, print, buffers): (&LayoutProjection<'_, '_>, bool, &mut Vec<String>),
    ) -> Result<Self, String> {
        let (terminal, _) = projection
            .focused_terminal()
            .ok_or_else(|| "No active terminal pane".to_string())?;
        let (_, ui, _, _, _, _) = projection
            .terminals
            .get(terminal)
            .map_err(|_| "Active terminal unavailable".to_string())?;
        let mut lines: Vec<(u32, String)> = ui
            .and_then(|state| state.retained.as_ref())
            .map(|state| {
                state
                    .viewport
                    .rows
                    .iter()
                    .map(|(idx, line)| {
                        let text: String = line.spans.iter().map(|s| s.text.as_str()).collect();
                        (*idx, text.trim_end().to_string())
                    })
                    .collect()
            })
            .unwrap_or_default();
        lines.sort_by_key(|(idx, _)| *idx);
        let count = lines.len();
        let text: String = lines
            .into_iter()
            .map(|(_, text)| text)
            .collect::<Vec<_>>()
            .join("\n");
        buffers.insert(0, text.clone());
        buffers.truncate(16);
        let notice = if print {
            text.replace('\n', " | ")
        } else {
            format!("Captured {count} lines into buffer0")
        };
        Ok(Self(notice))
    }
}

pub(crate) struct AppliedSettingPatch;

impl
    TryFrom<(
        &Query<'_, '_, &'static SettingsRegistry>,
        &mut Query<'_, '_, &'static mut SettingsDocument>,
        String,
        String,
    )> for AppliedSettingPatch
{
    type Error = String;

    fn try_from(
        (registries, documents, path, value): (
            &Query<'_, '_, &'static SettingsRegistry>,
            &mut Query<'_, '_, &'static mut SettingsDocument>,
            String,
            String,
        ),
    ) -> Result<Self, String> {
        let Some(registry) = registries.iter().next() else {
            return Err("settings registry unavailable".to_string());
        };
        let Some(mut document) = documents.iter_mut().next() else {
            return Err("settings unavailable".to_string());
        };
        let value = serde_json::from_str::<Value>(&value).unwrap_or_else(|_| Value::String(value));
        SettingsPatchApplied::try_from((
            registry,
            &mut *document,
            SettingsPatch {
                path,
                value,
                from_agent: false,
            },
        ))?;
        Ok(Self)
    }
}

pub(crate) struct FormattedSettingOptions(pub(crate) String);

impl
    TryFrom<(
        &Query<'_, '_, &'static LayoutSettings>,
        &Query<'_, '_, &'static mut SettingsDocument>,
        Option<&str>,
    )> for FormattedSettingOptions
{
    type Error = String;

    fn try_from(
        (layout_settings, documents, path): (
            &Query<'_, '_, &'static LayoutSettings>,
            &Query<'_, '_, &'static mut SettingsDocument>,
            Option<&str>,
        ),
    ) -> Result<Self, String> {
        match path {
            None => {
                let default_settings = LayoutSettings::default();
                let layout = layout_settings.iter().next().unwrap_or(&default_settings);
                Ok(Self(format!(
                    "layout.pane.gap={} · layout.pane.focus_follows_mouse={}",
                    layout.pane.gap, layout.pane.focus_follows_mouse
                )))
            }
            Some(path) => {
                let values = documents
                    .iter()
                    .next()
                    .map(|doc| doc.values.clone())
                    .unwrap_or_default();
                let root = Value::Object(values);
                let resolved = ResolvedSettingValue::try_from((&root, path))?.0;
                let formatted = match resolved {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                };
                Ok(Self(format!("{path} = {formatted}")))
            }
        }
    }
}

pub(crate) struct PasteBufferSummary(pub(crate) String);

impl From<&[String]> for PasteBufferSummary {
    fn from(entries: &[String]) -> Self {
        if entries.is_empty() {
            return Self("No paste buffers".to_string());
        }
        Self(
            entries
                .iter()
                .enumerate()
                .take(4)
                .map(|(idx, text)| {
                    let snippet: String = text.replace('\n', " ").chars().take(24).collect();
                    format!("buffer{idx} ({}B): {snippet}", text.len())
                })
                .collect::<Vec<_>>()
                .join(" · "),
        )
    }
}

pub(crate) struct PasteBufferBytes(pub(crate) Vec<u8>);

impl TryFrom<(&[String], Option<usize>)> for PasteBufferBytes {
    type Error = String;

    fn try_from((entries, index): (&[String], Option<usize>)) -> Result<Self, String> {
        let idx = index.unwrap_or(0);
        entries
            .get(idx)
            .cloned()
            .map(|text| Self(text.into_bytes()))
            .ok_or_else(|| format!("Paste buffer {idx} not found"))
    }
}

struct ResolvedSettingValue<'a>(&'a Value);

impl<'a> TryFrom<(&'a Value, &str)> for ResolvedSettingValue<'a> {
    type Error = String;

    fn try_from((root, path): (&'a Value, &str)) -> Result<Self, String> {
        let mut current = root;
        for segment in path.split('.') {
            if segment.is_empty() {
                continue;
            }
            if let Some((field, bracket)) = segment.split_once('[') {
                if !field.is_empty() {
                    current = current
                        .get(field)
                        .ok_or_else(|| format!("Unknown setting path: {path}"))?;
                }
                let mut rest = bracket;
                loop {
                    let (index_str, tail) = rest
                        .split_once(']')
                        .ok_or_else(|| format!("Unknown setting path: {path}"))?;
                    let index = index_str
                        .parse::<usize>()
                        .map_err(|_| format!("Unknown setting path: {path}"))?;
                    current = current
                        .get(index)
                        .ok_or_else(|| format!("Unknown setting path: {path}"))?;
                    if let Some(next_rest) = tail.strip_prefix('[') {
                        rest = next_rest;
                    } else if tail.is_empty() {
                        break;
                    } else {
                        return Err(format!("Unknown setting path: {path}"));
                    }
                }
            } else {
                current = current
                    .get(segment)
                    .ok_or_else(|| format!("Unknown setting path: {path}"))?;
            }
        }
        Ok(Self(current))
    }
}
