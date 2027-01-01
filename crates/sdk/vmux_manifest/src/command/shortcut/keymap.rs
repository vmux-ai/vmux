use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::iter;
use std::ops::{Deref, DerefMut};
use std::slice;

use bevy_ecs::component::Component;
use serde::ser::SerializeStruct;
use vmux_api::input::{ClaimedKey, KeyClaimsUiState};

use super::{ClaimedCombo, KeyCombo, KeyContext, NormalizedWhen, Shortcut, When};
use crate::command::definition::CommandDefinition;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeymapTable {
    pub bindings: Vec<(Source, Binding)>,
    pub registered: BTreeSet<String>,
    pub leader: Option<KeyCombo>,
    pub chord_timeout_ms: u64,
    pub repeat_timeout_ms: u64,
}

impl Default for KeymapTable {
    fn default() -> Self {
        Self {
            bindings: Vec::new(),
            registered: BTreeSet::new(),
            leader: None,
            chord_timeout_ms: Keymap::DEFAULT_CHORD_TIMEOUT_MS,
            repeat_timeout_ms: Keymap::DEFAULT_REPEAT_TIMEOUT_MS,
        }
    }
}

#[derive(Component, Debug, Clone, Default, PartialEq, Eq)]
pub struct Keymap(pub KeymapTable);

impl Deref for Keymap {
    type Target = KeymapTable;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Keymap {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub shortcut: Shortcut,
    pub command: String,
    pub when: Option<When>,
    pub repeatable: bool,
}

impl serde::Serialize for Binding {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("Binding", 4)?;
        state.serialize_field("shortcut", &self.shortcut.to_string())?;
        state.serialize_field("command", &self.command)?;
        state.serialize_field("when", &self.when)?;
        state.serialize_field("repeatable", &self.repeatable)?;
        state.end()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChordMatch {
    pub command: String,
    pub repeatable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChordLookup(pub Option<ChordMatch>);

impl From<(&Keymap, KeyCombo, KeyCombo)> for ChordLookup {
    fn from((keymap, prefix, pressed): (&Keymap, KeyCombo, KeyCombo)) -> Self {
        Self::from((&keymap.0, prefix, pressed))
    }
}

impl From<(&KeymapTable, KeyCombo, KeyCombo)> for ChordLookup {
    fn from((keymap, prefix, pressed): (&KeymapTable, KeyCombo, KeyCombo)) -> Self {
        let lookup = |second: &KeyCombo| {
            keymap
                .bindings
                .iter()
                .map(|(_, binding)| binding)
                .filter(|binding| match &binding.when {
                    Some(when) => when
                        .0
                        .iter()
                        .all(|term| KeyContext::NONE.0.contains(&term.key) != term.negated),
                    None => true,
                })
                .find_map(|binding| match &binding.shortcut {
                    Shortcut::Chord(bound_prefix, bound_second)
                        if *bound_prefix == prefix
                            && bound_second == second
                            && keymap.registered.contains(&binding.command) =>
                    {
                        Some(ChordMatch {
                            command: binding.command.clone(),
                            repeatable: binding.repeatable,
                        })
                    }
                    _ => None,
                })
        };
        if let Some(matched) = lookup(&pressed) {
            return Self(Some(matched));
        }
        let mut inherited = pressed;
        inherited.modifiers.ctrl &= !prefix.modifiers.ctrl;
        inherited.modifiers.alt &= !prefix.modifiers.alt;
        inherited.modifiers.super_key &= !prefix.modifiers.super_key;
        if inherited == pressed {
            return Self(None);
        }
        Self(lookup(&inherited))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Default,
    Settings,
    User,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct KeymapConflict {
    pub command_id: String,
    pub conflicting_command_id: String,
    pub chord: String,
    pub scope: Option<String>,
}

impl Keymap {
    const DEFAULT_CHORD_TIMEOUT_MS: u64 = 1000;
    const DEFAULT_REPEAT_TIMEOUT_MS: u64 = 500;
}

impl From<&[CommandDefinition]> for Keymap {
    fn from(definitions: &[CommandDefinition]) -> Self {
        let mut keymap = Self::default();
        let mut bindings = Vec::new();
        for definition in definitions {
            keymap.registered.extend(
                iter::once(definition.id.as_str())
                    .chain(definition.aliases.iter().map(String::as_str))
                    .map(str::to_string),
            );
            bindings.extend(
                Vec::<Binding>::from(definition)
                    .into_iter()
                    .map(|binding| (Source::Default, binding)),
            );
        }
        keymap.extend(bindings);
        keymap
    }
}

impl From<&Vec<CommandDefinition>> for Keymap {
    fn from(definitions: &Vec<CommandDefinition>) -> Self {
        Self::from(definitions.as_slice())
    }
}

impl Extend<(Source, Binding)> for KeymapTable {
    fn extend<I: IntoIterator<Item = (Source, Binding)>>(&mut self, bindings: I) {
        self.bindings.extend(bindings);
        self.bindings.sort_by_key(|(source, binding)| {
            let specificity = binding.when.as_ref().map_or(0, |when| when.0.len());
            (Reverse(*source), Reverse(specificity))
        });
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectCommand(pub Option<String>);

impl From<(&KeymapTable, &KeyCombo)> for DirectCommand {
    fn from((table, pressed): (&KeymapTable, &KeyCombo)) -> Self {
        let view = KeymapView::from((table, KeyContext::NONE));
        Self(
            (&view)
                .into_iter()
                .find_map(|binding| match &binding.shortcut {
                    Shortcut::Direct(combo)
                        if combo == pressed && table.registered.contains(&binding.command) =>
                    {
                        Some(binding.command.clone())
                    }
                    _ => None,
                }),
        )
    }
}

impl From<(&Keymap, &KeyCombo)> for DirectCommand {
    fn from((keymap, pressed): (&Keymap, &KeyCombo)) -> Self {
        Self::from((&keymap.0, pressed))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HasChordPrefix(pub bool);

impl From<(&KeymapTable, &KeyCombo)> for HasChordPrefix {
    fn from((table, pressed): (&KeymapTable, &KeyCombo)) -> Self {
        let view = KeymapView::from((table, KeyContext::NONE));
        Self((&view).into_iter().any(|binding| {
            table.registered.contains(&binding.command)
                && matches!(&binding.shortcut, Shortcut::Chord(prefix, _) if prefix == pressed)
        }))
    }
}

impl From<(&Keymap, &KeyCombo)> for HasChordPrefix {
    fn from((keymap, pressed): (&Keymap, &KeyCombo)) -> Self {
        Self::from((&keymap.0, pressed))
    }
}

impl From<&Keymap> for Vec<KeymapConflict> {
    fn from(keymap: &Keymap) -> Self {
        Self::from(&keymap.0)
    }
}

impl From<&KeymapTable> for Vec<KeymapConflict> {
    fn from(table: &KeymapTable) -> Self {
        let mut found = BTreeSet::new();
        for (index, (_, left)) in table.bindings.iter().enumerate() {
            if !table.registered.contains(&left.command) {
                continue;
            }
            let left_scope = left.when.as_ref().map(|when| NormalizedWhen::from(when).0);
            for (_, right) in table.bindings.iter().skip(index + 1) {
                if left.command == right.command || !table.registered.contains(&right.command) {
                    continue;
                }
                let right_scope = right.when.as_ref().map(|when| NormalizedWhen::from(when).0);
                if left_scope != right_scope {
                    continue;
                }
                let overlaps = left.shortcut == right.shortcut
                    || matches!(
                        (&left.shortcut, &right.shortcut),
                        (Shortcut::Direct(combo), Shortcut::Chord(prefix, _))
                            | (Shortcut::Chord(prefix, _), Shortcut::Direct(combo))
                            if combo == prefix
                    );
                if !overlaps {
                    continue;
                }
                found.insert(KeymapConflict {
                    command_id: left.command.clone(),
                    conflicting_command_id: right.command.clone(),
                    chord: left.shortcut.to_string(),
                    scope: left_scope.clone(),
                });
                found.insert(KeymapConflict {
                    command_id: right.command.clone(),
                    conflicting_command_id: left.command.clone(),
                    chord: right.shortcut.to_string(),
                    scope: right_scope,
                });
            }
        }
        found.into_iter().collect()
    }
}

pub struct KeymapView<'a> {
    keymap: &'a KeymapTable,
    keys: &'a BTreeSet<String>,
}

impl<'a> From<(&'a KeymapTable, &'a KeyContext)> for KeymapView<'a> {
    fn from((keymap, context): (&'a KeymapTable, &'a KeyContext)) -> Self {
        Self {
            keymap,
            keys: &context.0,
        }
    }
}

impl<'a> From<(&'a Keymap, &'a KeyContext)> for KeymapView<'a> {
    fn from((keymap, context): (&'a Keymap, &'a KeyContext)) -> Self {
        Self::from((&keymap.0, context))
    }
}

pub struct ApplicableBindings<'a> {
    iter: slice::Iter<'a, (Source, Binding)>,
    keys: &'a BTreeSet<String>,
}

impl<'a> Iterator for ApplicableBindings<'a> {
    type Item = &'a Binding;

    fn next(&mut self) -> Option<Self::Item> {
        for (_, binding) in self.iter.by_ref() {
            if let Some(when) = &binding.when
                && !when
                    .0
                    .iter()
                    .all(|term| self.keys.contains(&term.key) != term.negated)
            {
                continue;
            }
            return Some(binding);
        }
        None
    }
}

impl<'a> IntoIterator for &KeymapView<'a> {
    type Item = &'a Binding;
    type IntoIter = ApplicableBindings<'a>;

    fn into_iter(self) -> Self::IntoIter {
        ApplicableBindings {
            iter: self.keymap.bindings.iter(),
            keys: self.keys,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopedCommand(pub Option<String>);

impl From<(&KeymapView<'_>, &KeyCombo)> for ScopedCommand {
    fn from((view, pressed): (&KeymapView<'_>, &KeyCombo)) -> Self {
        Self(
            view.into_iter()
                .filter(|binding| binding.when.is_some())
                .find_map(|binding| match &binding.shortcut {
                    Shortcut::Direct(combo)
                        if combo == pressed
                            && view.keymap.registered.contains(&binding.command) =>
                    {
                        Some(binding.command.clone())
                    }
                    _ => None,
                }),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShortcutResolves(pub bool);

impl From<(&KeymapView<'_>, &Shortcut, &str)> for ShortcutResolves {
    fn from((view, shortcut, command): (&KeymapView<'_>, &Shortcut, &str)) -> Self {
        Self(
            view.into_iter()
                .find_map(|binding| {
                    if &binding.shortcut != shortcut {
                        return None;
                    }
                    view.keymap
                        .registered
                        .contains(&binding.command)
                        .then_some(binding.command.as_str() == command)
                })
                .unwrap_or(false),
        )
    }
}

impl From<&KeymapView<'_>> for KeyClaimsUiState {
    fn from(view: &KeymapView<'_>) -> Self {
        let mut keys: Vec<ClaimedKey> = Vec::new();
        for binding in view {
            if !view.keymap.registered.contains(&binding.command) {
                continue;
            }
            let combo = match &binding.shortcut {
                Shortcut::Direct(combo) => combo,
                Shortcut::Chord(prefix, _) => prefix,
            };
            let Ok(ClaimedCombo(claimed)) =
                ClaimedCombo::try_from((*combo, binding.command.as_str()))
            else {
                continue;
            };
            if keys
                .iter()
                .any(|key| key.code == claimed.code && key.mods == claimed.mods)
            {
                continue;
            }
            keys.push(claimed);
        }
        Self { keys }
    }
}
