use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::CollectionView;
use vmux_ecs::input::NativeKeyInput;
use vmux_feature::command::{
    Binding, CommandDefinition, KeyCombo, KeyContext, Keymap, Modifiers, ResolvedKey,
    ResolvedLocale, Shortcut,
};
use vmux_i18n::Locale;

use super::RebindCapture;
use super::inspector::{ProbeEval, ProbeMatch, ProbeSequence};
use crate::overrides::ShortcutOverridesDocument;
use crate::{
    ShortcutBinding, ShortcutConflict, ShortcutEntry, ShortcutGroup, ShortcutProbeStatus,
    ShortcutStroke, ShortcutUiState,
};

pub(super) struct ProjectedCatalog {
    pub(super) groups: Vec<ShortcutGroup>,
    pub(super) conflicts: Vec<ShortcutConflict>,
    pub(super) customized_count: u32,
}

#[derive(SystemParam)]
pub(super) struct CanonicalBindings<'w, 's> {
    keymaps: Query<'w, 's, Ref<'static, Keymap>>,
    definitions: Query<'w, 's, Ref<'static, CommandDefinition>>,
    locales: Query<'w, 's, Ref<'static, ResolvedLocale>>,
    overrides: Query<'w, 's, Ref<'static, ShortcutOverridesDocument>>,
}

impl CanonicalBindings<'_, '_> {
    pub(super) fn chord_timeout_ms(&self) -> u64 {
        self.keymaps
            .single()
            .map(|keymap| keymap.chord_timeout_ms)
            .unwrap_or_default()
    }

    pub(super) fn changed(&self) -> bool {
        if self
            .keymaps
            .single()
            .is_ok_and(|keymap| keymap.is_added() || keymap.is_changed())
        {
            return true;
        }
        if self
            .definitions
            .iter()
            .any(|definition| definition.is_added() || definition.is_changed())
        {
            return true;
        }
        if self
            .locales
            .iter()
            .next()
            .is_some_and(|locale| locale.is_added() || locale.is_changed())
        {
            return true;
        }
        self.overrides
            .single()
            .is_ok_and(|overrides| overrides.is_added() || overrides.is_changed())
    }

    pub(super) fn groups(&self, context: &KeyContext) -> Vec<ShortcutGroup> {
        self.catalog(context).groups
    }

    pub(super) fn catalog(&self, context: &KeyContext) -> ProjectedCatalog {
        let Ok(keymap) = self.keymaps.single() else {
            return ProjectedCatalog {
                groups: Vec::new(),
                conflicts: Vec::new(),
                customized_count: 0,
            };
        };
        let locale = self
            .locales
            .iter()
            .next()
            .map(|locale| locale.0.clone())
            .unwrap_or_else(Locale::preferred);
        let definitions = self.definitions.iter().collect::<Vec<_>>();
        let overrides = self.overrides.single().ok();
        ProjectedCatalog::from((
            &*keymap,
            definitions.as_slice(),
            &locale,
            overrides.as_deref(),
            context,
        ))
    }
}

struct CatalogConflicts {
    all: Vec<ShortcutConflict>,
    by_command: HashMap<String, Vec<ShortcutConflict>>,
}

impl From<&Keymap> for CatalogConflicts {
    fn from(keymap: &Keymap) -> Self {
        let mut unique_all = BTreeSet::new();
        let mut by_command: HashMap<String, Vec<ShortcutConflict>> = HashMap::new();
        for conflict in keymap.conflicts() {
            unique_all.insert((
                conflict.command_id.clone(),
                conflict.chord.clone(),
                conflict.scope.clone(),
            ));
            let entry = ShortcutConflict {
                command_id: conflict.conflicting_command_id,
                chord: conflict.chord,
                scope: conflict.scope,
            };
            let list = by_command.entry(conflict.command_id).or_default();
            if !list.contains(&entry) {
                list.push(entry);
            }
        }
        let all = unique_all
            .into_iter()
            .map(|(command_id, chord, scope)| ShortcutConflict {
                command_id,
                chord,
                scope,
            })
            .collect();
        Self { all, by_command }
    }
}

impl
    From<(
        &Keymap,
        &[Ref<'_, CommandDefinition>],
        &Locale,
        Option<&ShortcutOverridesDocument>,
        &KeyContext,
    )> for ProjectedCatalog
{
    fn from(
        (keymap, definitions, locale, overrides, context): (
            &Keymap,
            &[Ref<'_, CommandDefinition>],
            &Locale,
            Option<&ShortcutOverridesDocument>,
            &KeyContext,
        ),
    ) -> Self {
        let mut labels = HashMap::new();
        let mut default_chords = HashMap::new();
        for definition in definitions {
            labels.insert(
                definition.id.clone(),
                vmux_feature::command::LocalizedCommandName::from((&**definition, locale.as_str()))
                    .0,
            );
            let default_label = Binding::shortcut_label(definition);
            if !default_label.is_empty() {
                default_chords.insert(definition.id.clone(), default_label);
            }
        }
        let customized: HashSet<String> = overrides
            .map(|doc| {
                doc.overrides
                    .iter()
                    .map(|record| record.command_id.clone())
                    .collect()
            })
            .unwrap_or_default();
        let mut catalog_conflicts = CatalogConflicts::from(keymap);
        let mut grouped: BTreeMap<String, BTreeMap<(String, String), Vec<ShortcutBinding>>> =
            BTreeMap::new();
        let view = keymap.in_context(context);
        let general = locale.translate("shortcuts-general");
        for binding in keymap.bindings() {
            let Some(label) = labels.get(binding.command.as_str()) else {
                continue;
            };
            let (group, name) = match label.split_once(" > ") {
                Some((group, name)) => (group.to_string(), name.to_string()),
                None => (general.clone(), label.clone()),
            };
            let shortcuts = grouped
                .entry(group)
                .or_default()
                .entry((name, binding.command.clone()))
                .or_default();
            let mut shortcut = ShortcutBinding::from(&binding.shortcut);
            shortcut.resolves = view.resolves(&binding.shortcut, &binding.command);
            if let Some(when) = binding.when.as_ref() {
                shortcut.contexts.push(when.to_string());
            }
            if let Some(existing) = shortcuts
                .iter_mut()
                .find(|existing| existing.strokes == shortcut.strokes)
            {
                existing.resolves |= shortcut.resolves;
                for when in shortcut.contexts {
                    if !existing.contexts.contains(&when) {
                        existing.contexts.push(when);
                    }
                }
            } else {
                shortcuts.push(shortcut);
            }
        }
        for command_id in &customized {
            let Some(label) = labels.get(command_id.as_str()) else {
                continue;
            };
            let (group, name) = match label.split_once(" > ") {
                Some((group, name)) => (group.to_string(), name.to_string()),
                None => (general.clone(), label.clone()),
            };
            grouped
                .entry(group)
                .or_default()
                .entry((name, command_id.clone()))
                .or_default();
        }
        let mut groups = Vec::new();
        for (name, entries_map) in grouped {
            let mut entries = Vec::new();
            for ((entry_name, id), shortcuts) in entries_map {
                let is_customized = customized.contains(&id);
                let default_chord = default_chords.get(&id).cloned();
                let conflicts = catalog_conflicts.by_command.remove(&id).unwrap_or_default();
                entries.push(ShortcutEntry {
                    id,
                    name: entry_name,
                    shortcuts,
                    is_customized,
                    default_chord,
                    conflicts,
                });
            }
            groups.push(ShortcutGroup { name, entries });
        }
        Self {
            groups,
            conflicts: catalog_conflicts.all,
            customized_count: customized.len() as u32,
        }
    }
}

pub(super) struct GroupResolver<'a>(pub(super) &'a [ShortcutGroup]);

impl GroupResolver<'_> {
    pub(super) fn resolve(
        &self,
        sequence: &[ShortcutStroke],
    ) -> Option<(Vec<ShortcutStroke>, ProbeMatch)> {
        for group in self.0 {
            for entry in &group.entries {
                for shortcut in &entry.shortcuts {
                    if shortcut.resolves
                        && shortcut.strokes.len() > sequence.len()
                        && ProbeEval(&shortcut.strokes).starts_with(sequence)
                    {
                        return Some((
                            shortcut.strokes[..sequence.len()].to_vec(),
                            ProbeMatch::Pending,
                        ));
                    }
                }
            }
        }
        for group in self.0 {
            for entry in &group.entries {
                for shortcut in &entry.shortcuts {
                    if shortcut.resolves && ProbeEval(&shortcut.strokes).matches(sequence) {
                        return Some((shortcut.strokes.clone(), ProbeMatch::Direct));
                    }
                }
            }
        }
        for group in self.0 {
            for entry in &group.entries {
                for shortcut in &entry.shortcuts {
                    if shortcut.strokes.len() > sequence.len()
                        && ProbeEval(&shortcut.strokes).starts_with(sequence)
                    {
                        return Some((
                            shortcut.strokes[..sequence.len()].to_vec(),
                            ProbeMatch::PendingContextual,
                        ));
                    }
                }
            }
        }
        for group in self.0 {
            for entry in &group.entries {
                for shortcut in &entry.shortcuts {
                    if ProbeEval(&shortcut.strokes).matches(sequence) {
                        return Some((shortcut.strokes.clone(), ProbeMatch::Contextual));
                    }
                }
            }
        }
        None
    }
}

struct ResolvedProbeStatus(ShortcutProbeStatus);

impl From<(&[ShortcutGroup], &ProbeSequence, ProbeMatch)> for ResolvedProbeStatus {
    fn from((groups, sequence, phase): (&[ShortcutGroup], &ProbeSequence, ProbeMatch)) -> Self {
        if sequence.0.is_empty() {
            return Self(ShortcutProbeStatus::Idle);
        }
        if phase == ProbeMatch::Missed {
            return Self(ShortcutProbeStatus::Miss);
        }
        if ProbeEval::is_pending(phase) {
            return Self(ShortcutProbeStatus::Pending);
        }
        if ProbeEval::is_contextual(phase) {
            let mut labels = Vec::new();
            for group in groups {
                for entry in &group.entries {
                    for shortcut in &entry.shortcuts {
                        if !ProbeEval(&shortcut.strokes).matches(&sequence.0) {
                            continue;
                        }
                        let contexts = shortcut.contexts.join(" / ");
                        let label = if contexts.is_empty() {
                            entry.name.clone()
                        } else {
                            format!("{} · {}", entry.name, contexts)
                        };
                        if !labels.contains(&label) {
                            labels.push(label);
                        }
                    }
                }
            }
            return Self(ShortcutProbeStatus::Contextual(labels));
        }
        let mut names = Vec::new();
        for group in groups {
            for entry in &group.entries {
                for shortcut in &entry.shortcuts {
                    if shortcut.resolves
                        && ProbeEval(&shortcut.strokes).matches(&sequence.0)
                        && !names.contains(&entry.name)
                    {
                        names.push(entry.name.clone());
                    }
                }
            }
        }
        Self(ShortcutProbeStatus::Match(names))
    }
}

impl
    From<(
        &ProjectedCatalog,
        &ProbeSequence,
        ProbeMatch,
        CollectionView,
        &RebindCapture,
    )> for ShortcutUiState
{
    fn from(
        (catalog, sequence, phase, collection_view, recording): (
            &ProjectedCatalog,
            &ProbeSequence,
            ProbeMatch,
            CollectionView,
            &RebindCapture,
        ),
    ) -> Self {
        let active = !sequence.0.is_empty();
        let eval = ProbeEval(&sequence.0);
        let mut shortcut_count = 0u32;
        let mut groups = Vec::new();
        for group in &catalog.groups {
            let mut entries = Vec::new();
            for entry in &group.entries {
                shortcut_count = shortcut_count.saturating_add(entry.shortcuts.len() as u32);
                if active
                    && !entry
                        .shortcuts
                        .iter()
                        .any(|shortcut| eval.accepts(phase, shortcut))
                {
                    continue;
                }
                let mut entry = entry.clone();
                for shortcut in &mut entry.shortcuts {
                    shortcut.emphasized = active && eval.accepts(phase, shortcut);
                }
                entries.push(entry);
            }
            if !entries.is_empty() {
                groups.push(ShortcutGroup {
                    name: group.name.clone(),
                    entries,
                });
            }
        }
        let status = ResolvedProbeStatus::from((catalog.groups.as_slice(), sequence, phase)).0;
        ShortcutUiState {
            groups,
            probe_sequence: sequence.0.clone(),
            probe_status: status,
            shortcut_count,
            collection_view,
            conflicts: catalog.conflicts.clone(),
            customized_count: catalog.customized_count,
            recording_target: recording.0.clone(),
        }
    }
}

impl From<&Shortcut> for ShortcutBinding {
    fn from(shortcut: &Shortcut) -> Self {
        let strokes = match shortcut {
            Shortcut::Direct(combo) => vec![ShortcutStroke::from(combo)],
            Shortcut::Chord(prefix, second) => {
                vec![ShortcutStroke::from(prefix), ShortcutStroke::from(second)]
            }
        };
        Self {
            label: shortcut.display(),
            strokes,
            resolves: false,
            contexts: Vec::new(),
            emphasized: false,
        }
    }
}

impl From<&KeyCombo> for ShortcutStroke {
    fn from(combo: &KeyCombo) -> Self {
        Self {
            code: combo.code(),
            label: combo.key_label(),
            ctrl: combo.modifiers.ctrl,
            shift: combo.modifiers.shift,
            alt: combo.modifiers.alt,
            super_key: combo.modifiers.super_key,
        }
    }
}

impl From<&NativeKeyInput> for ShortcutStroke {
    fn from(input: &NativeKeyInput) -> Self {
        let modifiers = Modifiers {
            ctrl: input.modifiers.ctrl,
            shift: input.modifiers.shift,
            alt: input.modifiers.alt,
            super_key: input.modifiers.super_key,
        };
        let resolved = input
            .key
            .map(|key| KeyCombo { key, modifiers })
            .or_else(|| {
                ResolvedKey::parse(&input.text).map(|key| KeyCombo {
                    key: key.key,
                    modifiers,
                })
            });
        if let Some(combo) = resolved {
            return Self::from(&combo);
        }
        Self {
            code: format!("NativeKeyCode{}", input.native_code),
            label: if input.text.is_empty() {
                format!("0x{:02X}", input.native_code)
            } else {
                input.text.to_uppercase()
            },
            ctrl: modifiers.ctrl,
            shift: modifiers.shift,
            alt: modifiers.alt,
            super_key: modifiers.super_key,
        }
    }
}
