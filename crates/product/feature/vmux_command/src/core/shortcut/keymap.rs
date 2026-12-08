use bevy_ecs::component::Component;
use vmux_api::input::{ClaimedKey, KeyClaimsUiState};

use super::{KeyCombo, KeyContext, Shortcut, When};
use crate::core::definition::CommandDefinition;

#[derive(Component, Debug, Clone, Default)]
pub struct Keymap {
    #[allow(unknown_lints, vmux_ecs_ownership)]
    bindings: Vec<(Source, Binding)>,
    registered: std::collections::BTreeSet<String>,
    pub chord_timeout_ms: u64,
}

#[derive(Debug, Clone)]
pub struct Binding {
    pub shortcut: Shortcut,
    pub command: String,
    pub when: Option<When>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Default,
    Settings,
}

impl Keymap {
    const DEFAULT_CHORD_TIMEOUT_MS: u64 = 1000;

    pub fn defaults() -> Self {
        Self {
            bindings: Vec::new(),
            registered: std::collections::BTreeSet::new(),
            chord_timeout_ms: Self::DEFAULT_CHORD_TIMEOUT_MS,
        }
    }

    pub fn defaults_with(definitions: &[CommandDefinition]) -> Self {
        let mut keymap = Self::defaults();
        CommandDefinition::extend_keymap(definitions, &mut keymap);
        keymap
    }

    pub fn register<'a>(&mut self, ids: impl IntoIterator<Item = &'a str>) {
        self.registered.extend(ids.into_iter().map(str::to_string));
    }

    pub fn extend(&mut self, source: Source, bindings: impl IntoIterator<Item = Binding>) {
        self.bindings
            .extend(bindings.into_iter().map(|binding| (source, binding)));
        self.bindings.sort_by_key(|(source, binding)| {
            let specificity = binding.when.as_ref().map_or(0, When::specificity);
            (std::cmp::Reverse(*source), std::cmp::Reverse(specificity))
        });
    }

    pub fn bindings(&self) -> impl Iterator<Item = &Binding> {
        self.bindings.iter().map(|(_, binding)| binding)
    }

    pub fn set_leader(&mut self, leader: &KeyCombo) {
        for (_, binding) in &mut self.bindings {
            if let Shortcut::Chord(prefix, _) = &mut binding.shortcut {
                *prefix = *leader;
            }
        }
    }

    pub fn in_context<'a>(&'a self, context: &'a KeyContext) -> KeymapView<'a> {
        KeymapView {
            keymap: self,
            context,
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
}

pub struct KeymapView<'a> {
    keymap: &'a Keymap,
    context: &'a KeyContext,
}

impl KeymapView<'_> {
    fn applicable(&self) -> impl Iterator<Item = &Binding> {
        self.keymap
            .bindings()
            .filter(|binding| match &binding.when {
                Some(when) => when.matches(self.context),
                None => true,
            })
    }

    pub fn direct(&self, pressed: &KeyCombo) -> Option<String> {
        self.applicable()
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
        self.applicable()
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
        self.applicable().any(|binding| {
            self.keymap.recognizes(&binding.command)
                && matches!(&binding.shortcut, Shortcut::Chord(prefix, _) if prefix == pressed)
        })
    }

    pub fn chord(&self, prefix: &KeyCombo, pressed: &KeyCombo) -> Option<String> {
        if let Some(command) = self.chord_exact(prefix, pressed) {
            return Some(command);
        }
        let inherited = pressed.chord_second_after(prefix);
        if inherited == *pressed {
            return None;
        }
        self.chord_exact(prefix, &inherited)
    }

    fn chord_exact(&self, prefix: &KeyCombo, second: &KeyCombo) -> Option<String> {
        self.applicable()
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
    }

    pub fn resolves(&self, shortcut: &Shortcut, command: &str) -> bool {
        self.applicable()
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
        for binding in self.applicable() {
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
