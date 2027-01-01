use std::collections::BTreeSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_input::keyboard::KeyCode;
use serde::{Deserialize, Serialize};
use vmux_ecs::{DomainSet, UiIpcSet};
use vmux_manifest::command::{
    Binding, CommandDefinition, KeyCombo, Keymap, NormalizedWhen, Shortcut, Source, When,
};
use vmux_store::DocumentStoreSet;

use super::ShortcutSyncSet;
use crate::overrides::{OverrideEntry, OverridesDocument};
use crate::settings::{BindingDef, ResolvedKeyCombo, ResolvedShortcut, Settings};

pub const GLOBAL_HOTKEY_SCOPE: &str = "global";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlobalHotkeyBinding {
    pub command_id: String,
    pub chord: String,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlobalHotkeyBindings {
    pub bindings: Vec<GlobalHotkeyBinding>,
}

impl TryFrom<(&str, &KeyCombo)> for GlobalHotkeyBinding {
    type Error = ();

    fn try_from((command_id, combo): (&str, &KeyCombo)) -> Result<Self, Self::Error> {
        let key = match combo.key {
            KeyCode::Space => "Space".to_string(),
            KeyCode::Enter => "Enter".to_string(),
            KeyCode::Escape => "Escape".to_string(),
            KeyCode::Tab => "Tab".to_string(),
            KeyCode::Backspace => "Backspace".to_string(),
            KeyCode::Delete => "Delete".to_string(),
            KeyCode::ArrowUp => "Up".to_string(),
            KeyCode::ArrowDown => "Down".to_string(),
            KeyCode::ArrowLeft => "Left".to_string(),
            KeyCode::ArrowRight => "Right".to_string(),
            KeyCode::Comma => "Comma".to_string(),
            KeyCode::Period => "Period".to_string(),
            KeyCode::Slash => "Slash".to_string(),
            KeyCode::Semicolon => "Semicolon".to_string(),
            KeyCode::Minus => "Minus".to_string(),
            KeyCode::Equal => "Equal".to_string(),
            KeyCode::BracketLeft => "BracketLeft".to_string(),
            KeyCode::BracketRight => "BracketRight".to_string(),
            KeyCode::Backslash => "Backslash".to_string(),
            KeyCode::Backquote => "Grave".to_string(),
            other => {
                let debug = format!("{other:?}");
                if let Some(letter) = debug.strip_prefix("Key") {
                    letter.to_string()
                } else if let Some(digit) = debug.strip_prefix("Digit") {
                    digit.to_string()
                } else if matches!(
                    other,
                    KeyCode::F1
                        | KeyCode::F2
                        | KeyCode::F3
                        | KeyCode::F4
                        | KeyCode::F5
                        | KeyCode::F6
                        | KeyCode::F7
                        | KeyCode::F8
                        | KeyCode::F9
                        | KeyCode::F10
                        | KeyCode::F11
                        | KeyCode::F12
                ) {
                    debug
                } else {
                    return Err(());
                }
            }
        };
        let mut chord = String::new();
        if combo.modifiers.ctrl {
            chord.push_str("Ctrl+");
        }
        if combo.modifiers.alt {
            chord.push_str("Alt+");
        }
        if combo.modifiers.shift {
            chord.push_str("Shift+");
        }
        if combo.modifiers.super_key {
            chord.push_str("Super+");
        }
        chord.push_str(&key);
        Ok(Self {
            command_id: command_id.to_string(),
            chord,
        })
    }
}

pub(super) struct ShortcutSyncPlugin;

impl Plugin for ShortcutSyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostStartup,
            (rebuild_defaults, apply_overrides, project_global_hotkeys).chain(),
        )
        .add_systems(
            Update,
            (rebuild_defaults, apply_overrides, project_global_hotkeys)
                .chain()
                .in_set(ShortcutSyncSet)
                .after(UiIpcSet::Dispatch)
                .after(DocumentStoreSet::Collect)
                .before(DomainSet::Command),
        );
        let world = app.world_mut();
        if world
            .query::<&GlobalHotkeyBindings>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Global hotkey bindings"),
                GlobalHotkeyBindings::default(),
            ));
        }
    }
}

fn rebuild_defaults(
    settings: Query<Ref<Settings>>,
    overrides: Query<Ref<OverridesDocument>>,
    definitions: Query<Ref<CommandDefinition>>,
    mut keymap: Single<&mut Keymap>,
) {
    let definitions_changed = definitions
        .iter()
        .any(|definition| definition.is_added() || definition.is_changed());
    let settings = settings.iter().next();
    let settings_changed = settings
        .as_ref()
        .is_some_and(|settings| settings.is_changed());
    let overrides_changed = overrides
        .single()
        .is_ok_and(|overrides| overrides.is_changed());
    if !keymap.is_added() && !definitions_changed && !settings_changed && !overrides_changed {
        return;
    }

    let definitions = definitions
        .iter()
        .map(|definition| (*definition).clone())
        .collect::<Vec<_>>();
    let mut next = Keymap::from(&definitions);
    if let Some(settings) = settings {
        let leader = ResolvedKeyCombo::try_from(&settings.leader)
            .ok()
            .map(|combo| combo.0);
        next.leader = leader;
        next.chord_timeout_ms = settings.chord_timeout_ms;
        next.repeat_timeout_ms = settings.repeat_timeout_ms;
        if let Some(leader) = &leader {
            for (source, binding) in &mut next.bindings {
                if let Shortcut::Chord(prefix, second) = &mut binding.shortcut {
                    let is_leader_double = *source == Source::Default && *prefix == *second;
                    *prefix = *leader;
                    if is_leader_double {
                        *second = *leader;
                    }
                }
            }
        }

        let mut configured = Vec::new();
        for entry in &settings.bindings {
            let when = match entry.when.as_deref() {
                Some(raw) => {
                    let Some(parsed) = When::try_from(raw).ok() else {
                        tracing::warn!("ignoring shortcut binding with invalid when clause: {raw}");
                        continue;
                    };
                    Some(parsed)
                }
                None => None,
            };
            if matches!(entry.binding, BindingDef::Unbind) {
                next.bindings.retain(|(source, binding)| {
                    if *source != Source::Default || binding.command != entry.command {
                        return true;
                    }
                    match when.as_ref() {
                        Some(target) => binding.when.as_ref() != Some(target),
                        None => false,
                    }
                });
                continue;
            }
            let Ok(ResolvedShortcut(shortcut)) =
                ResolvedShortcut::try_from((&entry.binding, leader.as_ref()))
            else {
                continue;
            };
            configured.push(Binding {
                shortcut,
                command: entry.command.clone(),
                when,
                repeatable: entry.repeatable,
            });
        }
        next.extend(
            configured
                .into_iter()
                .map(|binding| (Source::Settings, binding)),
        );
    }
    keymap.set_if_neq(next);
}

fn apply_overrides(
    If(overrides): If<Single<Ref<OverridesDocument>>>,
    mut keymap: Single<&mut Keymap>,
) {
    if overrides.overrides.is_empty() {
        return;
    }
    if !keymap.is_added() && !keymap.is_changed() && !overrides.is_changed() {
        return;
    }
    let leader = keymap.leader;
    let mut user_bindings = Vec::new();
    for record in &overrides.overrides {
        let when = match record.scope.as_deref() {
            Some(raw) => match When::try_from(raw).ok() {
                Some(parsed) => Some(parsed),
                None => {
                    tracing::warn!(
                        "ignoring shortcut override for '{}' with invalid scope: {raw}",
                        record.command_id
                    );
                    continue;
                }
            },
            None => None,
        };
        let target_scope = when.as_ref().map(|when| NormalizedWhen::from(when).0);
        let mut preserved_repeatable = false;
        keymap.bindings.retain(|(_, binding)| {
            if binding.command != record.command_id {
                return true;
            }
            let matches_scope = match &target_scope {
                Some(scope) => {
                    binding
                        .when
                        .as_ref()
                        .map(|when| NormalizedWhen::from(when).0)
                        .as_ref()
                        == Some(scope)
                }
                None => true,
            };
            if matches_scope {
                preserved_repeatable |= binding.repeatable;
                return false;
            }
            true
        });
        if let OverrideEntry::Bound(def) = &record.entry {
            let Ok(ResolvedShortcut(shortcut)) = ResolvedShortcut::try_from((def, leader.as_ref()))
            else {
                tracing::warn!(
                    "ignoring shortcut override for '{}' with unsupported shortcut definition",
                    record.command_id
                );
                continue;
            };
            user_bindings.push(Binding {
                shortcut,
                command: record.command_id.clone(),
                when,
                repeatable: preserved_repeatable,
            });
        }
    }
    if !user_bindings.is_empty() {
        keymap.extend(
            user_bindings
                .into_iter()
                .map(|binding| (Source::User, binding)),
        );
    }
}

fn project_global_hotkeys(
    If(keymap): If<Single<&Keymap, Changed<Keymap>>>,
    If(mut global_hotkeys): If<Single<&mut GlobalHotkeyBindings>>,
) {
    let mut seen = BTreeSet::new();
    let mut bindings = Vec::new();
    for (_, binding) in &keymap.bindings {
        if !keymap.registered.contains(&binding.command) {
            continue;
        }
        let is_global = binding
            .when
            .as_ref()
            .is_some_and(|when| NormalizedWhen::from(when).0 == GLOBAL_HOTKEY_SCOPE);
        if !is_global || !seen.insert(binding.command.clone()) {
            continue;
        }
        let Shortcut::Direct(combo) = &binding.shortcut else {
            continue;
        };
        if let Ok(global_binding) = GlobalHotkeyBinding::try_from((binding.command.as_str(), combo))
        {
            bindings.push(global_binding);
        }
    }
    bindings.sort_by(|left, right| left.command_id.cmp(&right.command_id));
    global_hotkeys.set_if_neq(GlobalHotkeyBindings { bindings });
}
