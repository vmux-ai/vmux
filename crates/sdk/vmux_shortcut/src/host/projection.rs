use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use bevy_ecs::prelude::*;
use vmux_ecs::CollectionView;
use vmux_ecs::input::NativeKeyInput;
use vmux_i18n::{Locale, LocalizedText};
use vmux_manifest::command::{
    Binding, CommandDefinition, KeyCombo, KeyContext, KeyLabel, Keymap, KeymapConflict, KeymapView,
    LocalizedCommandName, Modifiers, ResolvedKey, Shortcut, ShortcutResolves,
};

use super::RebindCapture;
use super::inspector::{ProbeAccepts, ProbeMatch, ProbeSequence, SequenceMatches};
use crate::overrides::OverridesDocument;
use crate::{BindingView, CatalogSnapshot, Conflict, Entry, Group, ProbeStatus, Stroke};

pub(super) struct ProjectedCatalog {
    pub(super) groups: Vec<Group>,
    pub(super) conflicts: Vec<Conflict>,
    pub(super) customized_count: u32,
}

struct CatalogConflicts {
    all: Vec<Conflict>,
    by_command: HashMap<String, Vec<Conflict>>,
}

impl From<&Keymap> for CatalogConflicts {
    fn from(keymap: &Keymap) -> Self {
        let mut unique_all = BTreeSet::new();
        let mut by_command: HashMap<String, Vec<Conflict>> = HashMap::new();
        for conflict in Vec::<KeymapConflict>::from(keymap) {
            unique_all.insert((
                conflict.command_id.clone(),
                conflict.chord.clone(),
                conflict.scope.clone(),
            ));
            let entry = Conflict {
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
            .map(|(command_id, chord, scope)| Conflict {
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
        Option<&OverridesDocument>,
        &KeyContext,
    )> for ProjectedCatalog
{
    fn from(
        (keymap, definitions, locale, overrides, context): (
            &Keymap,
            &[Ref<'_, CommandDefinition>],
            &Locale,
            Option<&OverridesDocument>,
            &KeyContext,
        ),
    ) -> Self {
        let mut labels = HashMap::new();
        let mut default_chords = HashMap::new();
        for definition in definitions {
            labels.insert(
                definition.id.clone(),
                LocalizedCommandName::from((&**definition, locale.as_ref())).0,
            );
            let default_label = definition.shortcut_label.clone().or_else(|| {
                Vec::<Binding>::from(&**definition)
                    .first()
                    .map(|b| b.shortcut.to_string())
            });
            if let Some(default_label) = default_label.filter(|label| !label.is_empty()) {
                default_chords.insert(definition.id.clone(), default_label);
            }
        }
        let customized: HashSet<String> = overrides
            .into_iter()
            .flat_map(|doc| doc.overrides.iter().map(|r| r.command_id.clone()))
            .collect();
        let mut catalog_conflicts = CatalogConflicts::from(keymap);
        let mut grouped: BTreeMap<String, BTreeMap<(String, String), Vec<BindingView>>> =
            BTreeMap::new();
        let view = KeymapView::from((keymap, context));
        let general = String::from(LocalizedText(locale, "shortcuts-general"));
        for (_, binding) in &keymap.bindings {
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
            let mut shortcut = BindingView::from(&binding.shortcut);
            shortcut.resolves =
                ShortcutResolves::from((&view, &binding.shortcut, binding.command.as_str())).0;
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
                entries.push(Entry {
                    id,
                    name: entry_name,
                    shortcuts,
                    is_customized,
                    default_chord,
                    conflicts,
                });
            }
            groups.push(Group { name, entries });
        }
        Self {
            groups,
            conflicts: catalog_conflicts.all,
            customized_count: customized.len() as u32,
        }
    }
}

struct ResolvedProbeStatus(ProbeStatus);

impl From<(&[Group], &ProbeSequence, ProbeMatch)> for ResolvedProbeStatus {
    fn from((groups, sequence, phase): (&[Group], &ProbeSequence, ProbeMatch)) -> Self {
        if sequence.0.is_empty() {
            return Self(ProbeStatus::Idle);
        }
        if phase == ProbeMatch::Missed {
            return Self(ProbeStatus::Miss);
        }
        if matches!(phase, ProbeMatch::Pending | ProbeMatch::PendingContextual) {
            return Self(ProbeStatus::Pending);
        }
        if matches!(
            phase,
            ProbeMatch::PendingContextual | ProbeMatch::Contextual
        ) {
            let mut labels = Vec::new();
            for group in groups {
                for entry in &group.entries {
                    for shortcut in &entry.shortcuts {
                        if !bool::from(SequenceMatches(&shortcut.strokes, &sequence.0)) {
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
            return Self(ProbeStatus::Contextual(labels));
        }
        let mut names = Vec::new();
        for group in groups {
            for entry in &group.entries {
                for shortcut in &entry.shortcuts {
                    if shortcut.resolves
                        && bool::from(SequenceMatches(&shortcut.strokes, &sequence.0))
                        && !names.contains(&entry.name)
                    {
                        names.push(entry.name.clone());
                    }
                }
            }
        }
        Self(ProbeStatus::Match(names))
    }
}

impl
    From<(
        &ProjectedCatalog,
        &ProbeSequence,
        ProbeMatch,
        CollectionView,
        &RebindCapture,
    )> for CatalogSnapshot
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
                        .any(|shortcut| bool::from(ProbeAccepts(&sequence.0, phase, shortcut)))
                {
                    continue;
                }
                let mut entry = entry.clone();
                for shortcut in &mut entry.shortcuts {
                    shortcut.emphasized =
                        active && bool::from(ProbeAccepts(&sequence.0, phase, shortcut));
                }
                entries.push(entry);
            }
            if !entries.is_empty() {
                groups.push(Group {
                    name: group.name.clone(),
                    entries,
                });
            }
        }
        let status = ResolvedProbeStatus::from((catalog.groups.as_slice(), sequence, phase)).0;
        CatalogSnapshot {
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

impl From<&Shortcut> for BindingView {
    fn from(shortcut: &Shortcut) -> Self {
        let strokes = match shortcut {
            Shortcut::Direct(combo) => vec![Stroke::from(combo)],
            Shortcut::Chord(prefix, second) => {
                vec![Stroke::from(prefix), Stroke::from(second)]
            }
        };
        Self {
            label: shortcut.to_string(),
            strokes,
            resolves: false,
            contexts: Vec::new(),
            emphasized: false,
        }
    }
}

impl From<&KeyCombo> for Stroke {
    fn from(combo: &KeyCombo) -> Self {
        Self {
            code: format!("{:?}", combo.key),
            label: KeyLabel(combo.key).to_string(),
            ctrl: combo.modifiers.ctrl,
            shift: combo.modifiers.shift,
            alt: combo.modifiers.alt,
            super_key: combo.modifiers.super_key,
        }
    }
}

impl From<&NativeKeyInput> for Stroke {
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
                ResolvedKey::try_from(input.text.as_str())
                    .ok()
                    .map(|key| KeyCombo {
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
