use bevy::ecs::system::SystemParam;
use bevy::prelude::{Entity, MessageWriter, Query, ResMut, With};
use serde_json::{Value, json};
use vmux_command::{CommandDefinition, CommandInvocation, Keymap, KeymapOps};
use vmux_terminal::ProcessExited;

use crate::driver::io::TuiFs;
use crate::session::TuiPasteBuffers;
use crate::world::{BootConfig, LayoutProjection};

use super::command_parse::PromptPathResolver;

#[derive(SystemParam)]
pub(crate) struct PromptPaneExec<'w, 's> {
    pub(crate) exited_terminals: Query<'w, 's, (), With<ProcessExited>>,
}

impl PromptPaneExec<'_, '_> {
    pub(crate) fn pipe_pane(
        &self,
        projection: &LayoutProjection,
        boot: &BootConfig,
        path: Option<String>,
        invocations: &mut MessageWriter<CommandInvocation>,
    ) -> Result<Option<String>, String> {
        let Some(raw) = path else {
            invocations.write(
                CommandInvocation::new(Entity::PLACEHOLDER, "pipe_pane")
                    .with_arguments(json!({ "path": Value::Null })),
            );
            return Ok(Some("pipe-pane: toggled".to_string()));
        };
        let active_dir = projection.active_project_dir(&boot.cwd);
        let resolved = PromptPathResolver(&active_dir).expand(&raw);
        TuiFs::validate_pipe_target(&resolved)?;
        let resolved_str = resolved.to_string_lossy().into_owned();
        invocations.write(
            CommandInvocation::new(Entity::PLACEHOLDER, "pipe_pane")
                .with_arguments(json!({ "path": resolved_str })),
        );
        Ok(Some(format!("pipe-pane: {}", resolved.display())))
    }

    pub(crate) fn respawn_pane(
        &self,
        projection: &LayoutProjection,
        kill: bool,
        invocations: &mut MessageWriter<CommandInvocation>,
    ) -> Result<Option<String>, String> {
        let tab = projection.active_tab().ok_or("No active terminal pane")?;
        let pane = projection
            .focused_pane_in(tab)
            .ok_or("No active terminal pane")?;
        let stack = projection
            .active_stack_of(pane)
            .ok_or("No active terminal pane")?;
        let terminal = projection
            .terminal_of(stack)
            .ok_or("No active terminal pane")?;
        let (pid, ..) = projection
            .terminals
            .get(terminal)
            .map_err(|_| "No active terminal pane")?;
        if pid.is_some() && !self.exited_terminals.contains(terminal) && !kill {
            return Err("Pane is still running; pass -k to kill and respawn".into());
        }
        invocations.write(CommandInvocation::new(Entity::PLACEHOLDER, "respawn_pane"));
        Ok(None)
    }
}

#[derive(SystemParam)]
pub(crate) struct PromptOptionsExec<'w, 's> {
    pub(crate) buffers: ResMut<'w, TuiPasteBuffers>,
    pub(crate) definitions: Query<'w, 's, &'static CommandDefinition>,
    pub(crate) keymaps: Query<'w, 's, &'static Keymap>,
}

impl PromptOptionsExec<'_, '_> {
    pub(crate) fn list_keys(&mut self) -> String {
        let mut rows = Vec::new();
        for keymap in &self.keymaps {
            for b in KeymapOps(keymap).bindings() {
                rows.push(format!("{} -> {}", b.shortcut.display(), b.command));
            }
        }
        if rows.is_empty() {
            for def in &self.definitions {
                for s in &def.shortcuts {
                    rows.push(format!("{} -> {}", s.key, def.id));
                }
            }
        }
        rows.sort();
        rows.dedup();
        if rows.is_empty() {
            return "No key bindings registered".to_string();
        }
        self.buffers.entries.insert(0, rows.join("\n"));
        self.buffers.entries.truncate(16);
        let preview = rows.iter().take(4).cloned().collect::<Vec<_>>().join(" · ");
        format!("keys ({}): {preview}", rows.len())
    }

    pub(crate) fn capture_pane(
        &mut self,
        projection: &LayoutProjection,
        print: bool,
    ) -> Result<Option<String>, String> {
        let (terminal, _) = projection
            .focused_terminal()
            .ok_or_else(|| "No active terminal pane".to_string())?;
        let (_, ui, _, _, _, _) = projection
            .terminals
            .get(terminal)
            .map_err(|_| "Active terminal unavailable".to_string())?;
        let mut lines: Vec<(u32, String)> = ui
            .and_then(|state| vmux_ecs::UiStateOps(state).current())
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
        let captured: String = lines
            .into_iter()
            .map(|(_, text)| text)
            .collect::<Vec<_>>()
            .join("\n");
        self.buffers.entries.insert(0, captured.clone());
        self.buffers.entries.truncate(16);
        Ok(Some(if print {
            captured.replace('\n', " | ")
        } else {
            format!("Captured {count} lines into buffer0")
        }))
    }
}

pub(crate) struct PasteBufferSummary<'a>(pub(crate) &'a [String]);

impl PasteBufferSummary<'_> {
    pub(crate) fn format(self) -> String {
        if self.0.is_empty() {
            return "No paste buffers".to_string();
        }
        self.0
            .iter()
            .enumerate()
            .take(4)
            .map(|(idx, text)| {
                let snippet: String = text.replace('\n', " ").chars().take(24).collect();
                format!("buffer{idx} ({}B): {snippet}", text.len())
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }

    pub(crate) fn bytes_at(self, index: Option<usize>) -> Result<Vec<u8>, String> {
        let idx = index.unwrap_or(0);
        self.0
            .get(idx)
            .cloned()
            .map(String::into_bytes)
            .ok_or_else(|| format!("Paste buffer {idx} not found"))
    }
}

pub(crate) struct SettingsJsonPath<'a>(pub(crate) &'a Value);

impl<'a> SettingsJsonPath<'a> {
    pub(crate) fn format_lookup(self, path: &str) -> Result<String, String> {
        let formatted = match self.lookup(path)? {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        Ok(format!("{path} = {formatted}"))
    }

    pub(crate) fn lookup(self, path: &str) -> Result<&'a Value, String> {
        let mut current = self.0;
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
        Ok(current)
    }
}
