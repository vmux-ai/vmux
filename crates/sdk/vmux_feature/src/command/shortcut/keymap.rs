use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::iter;
use std::ops::{Deref, DerefMut};
use std::slice;

use bevy_ecs::component::Component;
use serde::ser::SerializeStruct;
use vmux_api::input::{ClaimedKey, KeyClaimsUiState};

use super::{KeyCombo, KeyContext, Shortcut, When};
use crate::command::definition::CommandDefinition;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeymapTable {
    pub bindings: Vec<(Source, Binding)>,
    registered: BTreeSet<String>,
    pub leader: Option<KeyCombo>,
    pub chord_timeout_ms: u64,
    pub repeat_timeout_ms: u64,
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
        state.serialize_field("shortcut", &self.shortcut.display())?;
        state.serialize_field("command", &self.command)?;
        state.serialize_field("when", &self.when)?;
        state.serialize_field("repeatable", &self.repeatable)?;
        state.end()
    }
}

impl Binding {
    pub fn shortcut_label(definition: &CommandDefinition) -> String {
        if let Some(label) = &definition.shortcut_label {
            return label.clone();
        }
        Vec::<Self>::from(definition)
            .into_iter()
            .next()
            .map(|binding| binding.shortcut.display())
            .unwrap_or_default()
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
        let lookup = |second: &KeyCombo| {
            keymap
                .bindings
                .iter()
                .map(|(_, binding)| binding)
                .filter(|binding| match &binding.when {
                    Some(when) => when.matches(KeyContext::NONE),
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
        let inherited = pressed.chord_second_after(&prefix);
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

    pub fn defaults() -> Self {
        Self(KeymapTable {
            bindings: Vec::new(),
            registered: BTreeSet::new(),
            leader: None,
            chord_timeout_ms: Self::DEFAULT_CHORD_TIMEOUT_MS,
            repeat_timeout_ms: Self::DEFAULT_REPEAT_TIMEOUT_MS,
        })
    }

    pub fn defaults_with(definitions: &[CommandDefinition]) -> Self {
        let mut keymap = Self::defaults();
        let mut bindings = Vec::new();
        for definition in definitions {
            keymap.register(
                iter::once(definition.id.as_str())
                    .chain(definition.aliases.iter().map(String::as_str)),
            );
            bindings.extend(Vec::<Binding>::from(definition));
        }
        keymap.extend(Source::Default, bindings);
        keymap
    }
}

impl KeymapTable {
    pub fn bindings(&self) -> impl Iterator<Item = &Binding> + '_ {
        self.bindings.iter().map(|(_, binding)| binding)
    }

    pub fn in_context<'a>(&'a self, context: &'a KeyContext) -> KeymapView<'a> {
        KeymapView {
            keymap: self,
            keys: &context.0,
        }
    }

    pub fn direct(&self, pressed: &KeyCombo) -> Option<String> {
        self.in_context(KeyContext::NONE).direct(pressed)
    }

    pub fn has_chord_prefix(&self, pressed: &KeyCombo) -> bool {
        self.in_context(KeyContext::NONE).has_chord_prefix(pressed)
    }

    pub fn chord(&self, prefix: &KeyCombo, pressed: &KeyCombo) -> Option<String> {
        self.in_context(KeyContext::NONE).chord(prefix, pressed)
    }

    pub fn recognizes(&self, id: &str) -> bool {
        self.registered.contains(id)
    }

    pub fn register<'a>(&mut self, ids: impl IntoIterator<Item = &'a str>) {
        self.registered.extend(ids.into_iter().map(str::to_string));
    }

    pub fn extend(&mut self, source: Source, bindings: impl IntoIterator<Item = Binding>) {
        self.bindings
            .extend(bindings.into_iter().map(|binding| (source, binding)));
        self.bindings.sort_by_key(|(source, binding)| {
            let specificity = binding.when.as_ref().map_or(0, When::specificity);
            (Reverse(*source), Reverse(specificity))
        });
    }

    pub fn conflicts(&self) -> Vec<KeymapConflict> {
        let mut found = BTreeSet::new();
        for (index, (_, left)) in self.bindings.iter().enumerate() {
            if !self.recognizes(&left.command) {
                continue;
            }
            let left_scope = left.when.as_ref().map(When::normalized);
            for (_, right) in self.bindings.iter().skip(index + 1) {
                if left.command == right.command || !self.recognizes(&right.command) {
                    continue;
                }
                let right_scope = right.when.as_ref().map(When::normalized);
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
                    chord: left.shortcut.display(),
                    scope: left_scope.clone(),
                });
                found.insert(KeymapConflict {
                    command_id: right.command.clone(),
                    conflicting_command_id: left.command.clone(),
                    chord: right.shortcut.display(),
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

impl<'a> KeymapView<'a> {
    pub fn direct(&self, pressed: &KeyCombo) -> Option<String> {
        self.into_iter()
            .find_map(|binding| match &binding.shortcut {
                Shortcut::Direct(combo)
                    if combo == pressed && self.keymap.recognizes(&binding.command) =>
                {
                    Some(binding.command.clone())
                }
                _ => None,
            })
    }

    pub fn scoped(&self, pressed: &KeyCombo) -> Option<String> {
        self.into_iter()
            .filter(|binding| binding.when.is_some())
            .find_map(|binding| match &binding.shortcut {
                Shortcut::Direct(combo)
                    if combo == pressed && self.keymap.recognizes(&binding.command) =>
                {
                    Some(binding.command.clone())
                }
                _ => None,
            })
    }

    pub fn has_chord_prefix(&self, pressed: &KeyCombo) -> bool {
        self.into_iter().any(|binding| {
            self.keymap.recognizes(&binding.command)
                && matches!(&binding.shortcut, Shortcut::Chord(prefix, _) if prefix == pressed)
        })
    }

    pub fn chord(&self, prefix: &KeyCombo, pressed: &KeyCombo) -> Option<String> {
        let lookup = |second: &KeyCombo| {
            self.into_iter()
                .find_map(|binding| match &binding.shortcut {
                    Shortcut::Chord(bound_prefix, bound_second)
                        if bound_prefix == prefix
                            && bound_second == second
                            && self.keymap.recognizes(&binding.command) =>
                    {
                        Some(binding.command.clone())
                    }
                    _ => None,
                })
        };
        if let Some(command) = lookup(pressed) {
            return Some(command);
        }
        let inherited = pressed.chord_second_after(prefix);
        if inherited == *pressed {
            return None;
        }
        lookup(&inherited)
    }

    pub fn resolves(&self, shortcut: &Shortcut, command: &str) -> bool {
        self.into_iter()
            .find_map(|binding| {
                if &binding.shortcut != shortcut {
                    return None;
                }
                self.keymap
                    .recognizes(&binding.command)
                    .then_some(binding.command.as_str() == command)
            })
            .unwrap_or(false)
    }

    pub fn claims(&self) -> KeyClaimsUiState {
        let mut keys: Vec<ClaimedKey> = Vec::new();
        for binding in self {
            if !self.keymap.recognizes(&binding.command) {
                continue;
            }
            let combo = match &binding.shortcut {
                Shortcut::Direct(combo) => combo,
                Shortcut::Chord(prefix, _) => prefix,
            };
            let Some(claimed) = combo.claimed(&binding.command) else {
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
        KeyClaimsUiState { keys }
    }
}
