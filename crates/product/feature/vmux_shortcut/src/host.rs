use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use inspector::{
    ProbeEval, ProbeExpireSet, ProbeMatch, ProbePendingAt, ProbeSequence, ShortcutProbePlugin,
};
use intercept::{CloseArm, ShortcutCapture, ShortcutInterceptPlugin};
use std::collections::{BTreeMap, HashMap};
use vmux_command::{
    CommandDefinition, KeyCombo, KeyContext, Keymap, Modifiers, ResolvedKey, ResolvedLocale,
    Shortcut,
};
use vmux_ecs::page::HostedUiPlugin;
use vmux_ecs::{
    CollectionView, PageOpenSet, PageOpenTask, UiEvent, UiIpcEventPlugin, UiPageReady, UiState,
    UiStatePlugin, UiStateWrite,
};
use vmux_feature::manifest::FeaturePlugin;
use vmux_i18n::Locale;
use vmux_input::NativeKeyInput;
use vmux_layout::space::{Space, SpaceHierarchy};
use vmux_layout::stack::CloseStackRequest;

use crate::{
    ShortcutBinding, ShortcutCollectionViewRequest, ShortcutEntry, ShortcutGroup,
    ShortcutProbeClearRequest, ShortcutProbePressRequest, ShortcutProbeStatus, ShortcutStroke,
    ShortcutUiState,
};

pub use intercept::ShortcutCaptureSet;

mod inspector;
mod intercept;
#[cfg(test)]
mod tests;

#[vmux_page::page]
pub struct ShortcutPlugin;

impl Plugin for ShortcutPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeaturePlugin::<crate::Feature>::default());
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::ShortcutPage::plugin());
        app.add_plugins((
            crate::claim::ClaimPlugin,
            crate::input::ShortcutInputPlugin,
            ShortcutProbePlugin,
            ShortcutInterceptPlugin,
            HostedUiPlugin::<Shortcuts>::new(Self::manifest()),
            UiIpcEventPlugin::<(
                ShortcutProbePressRequest,
                ShortcutProbeClearRequest,
                ShortcutCollectionViewRequest,
            )>::default(),
            UiStatePlugin::<ShortcutUiState>::default(),
        ))
        .add_message::<NativeKeyInput>()
        .add_message::<CloseStackRequest>()
        .add_observer(sync_ready)
        .add_observer(collection_view)
        .add_systems(
            Update,
            normalize_alias
                .after(PageOpenSet::ResolveTarget)
                .before(PageOpenSet::HandleKnownPages)
                .run_if(any_with_component::<PageOpenTask>),
        )
        .add_systems(
            Update,
            publish_state
                .after(ProbeExpireSet)
                .run_if(any_with_component::<Shortcuts>),
        );
    }
}

#[derive(Component, Default)]
#[require(UiState<ShortcutUiState>)]
#[require(
    ShortcutCapture,
    ProbeSequence,
    ProbeMatch,
    ProbePendingAt,
    CloseArm,
    CollectionView
)]
struct Shortcuts;

#[derive(SystemParam)]
struct CanonicalBindings<'w, 's> {
    keymaps: Query<'w, 's, Ref<'static, Keymap>>,
    definitions: Query<'w, 's, Ref<'static, CommandDefinition>>,
    locale: Option<Res<'w, ResolvedLocale>>,
}

impl CanonicalBindings<'_, '_> {
    fn chord_timeout_ms(&self) -> u64 {
        self.keymaps
            .single()
            .map(|keymap| keymap.chord_timeout_ms)
            .unwrap_or_default()
    }

    fn changed(&self) -> bool {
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
        self.locale
            .as_ref()
            .is_some_and(|locale| locale.is_added() || locale.is_changed())
    }

    fn groups(&self, context: &KeyContext) -> Vec<ShortcutGroup> {
        let Ok(keymap) = self.keymaps.single() else {
            return Vec::new();
        };
        let locale = self
            .locale
            .as_deref()
            .map(|locale| locale.0.clone())
            .unwrap_or_else(Locale::preferred);
        let mut labels = HashMap::new();
        for definition in &self.definitions {
            labels.insert(
                definition.id.clone(),
                vmux_command::CommandCatalog::localized_name(&definition, locale.as_str()),
            );
        }

        let mut grouped: BTreeMap<String, BTreeMap<(String, String), Vec<ShortcutBinding>>> =
            BTreeMap::new();
        let view = keymap.in_context(context);
        for binding in keymap.bindings() {
            let Some(label) = labels.get(binding.command.as_str()) else {
                continue;
            };
            let (group, name) = match label.split_once(" > ") {
                Some((group, name)) => (group.to_string(), name.to_string()),
                None => (locale.translate("shortcuts-general"), label.clone()),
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

        let mut groups = Vec::new();
        for (name, entries_map) in grouped {
            let mut entries = Vec::new();
            for ((entry_name, id), shortcuts) in entries_map {
                entries.push(ShortcutEntry {
                    id,
                    name: entry_name,
                    shortcuts,
                });
            }
            groups.push(ShortcutGroup { name, entries });
        }
        groups
    }
}

struct GroupResolver<'a>(&'a [ShortcutGroup]);

impl GroupResolver<'_> {
    fn resolve(&self, sequence: &[ShortcutStroke]) -> Option<(Vec<ShortcutStroke>, ProbeMatch)> {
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

    fn probe_status(&self, sequence: &ProbeSequence, phase: ProbeMatch) -> ShortcutProbeStatus {
        if sequence.0.is_empty() {
            return ShortcutProbeStatus::Idle;
        }
        if phase == ProbeMatch::Missed {
            return ShortcutProbeStatus::Miss;
        }
        if ProbeEval::is_pending(phase) {
            return ShortcutProbeStatus::Pending;
        }
        if ProbeEval::is_contextual(phase) {
            let mut labels = Vec::new();
            for group in self.0 {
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
            return ShortcutProbeStatus::Contextual(labels);
        }
        let mut names = Vec::new();
        for group in self.0 {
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
        ShortcutProbeStatus::Match(names)
    }
}

impl From<(&[ShortcutGroup], &ProbeSequence, ProbeMatch, CollectionView)> for ShortcutUiState {
    fn from(
        (all_groups, sequence, phase, collection_view): (
            &[ShortcutGroup],
            &ProbeSequence,
            ProbeMatch,
            CollectionView,
        ),
    ) -> Self {
        let active = !sequence.0.is_empty();
        let eval = ProbeEval(&sequence.0);
        let mut shortcut_count = 0u32;
        let mut groups = Vec::new();
        for group in all_groups {
            let mut entries = Vec::new();
            for entry in &group.entries {
                shortcut_count = shortcut_count.saturating_add(entry.shortcuts.len() as u32);
                if !entry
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
        let status = GroupResolver(all_groups).probe_status(sequence, phase);
        ShortcutUiState {
            groups,
            probe_sequence: sequence.0.clone(),
            probe_status: status,
            shortcut_count,
            collection_view,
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

fn sync_ready(
    trigger: On<UiPageReady>,
    mut views: Query<(&mut Shortcuts, &mut CollectionView)>,
    hierarchy: SpaceHierarchy,
    spaces: Query<&CollectionView, (With<Space>, Without<Shortcuts>)>,
) {
    let webview = trigger.event().page;
    let Ok((mut marker, mut view)) = views.get_mut(webview) else {
        return;
    };
    *view = hierarchy
        .get(webview)
        .and_then(|space| spaces.get(space).ok())
        .copied()
        .unwrap_or_default();
    marker.set_changed();
}

fn collection_view(
    trigger: On<UiEvent<ShortcutCollectionViewRequest>>,
    hierarchy: SpaceHierarchy,
    mut spaces: Query<&mut CollectionView, (With<Space>, Without<Shortcuts>)>,
    mut views: Query<&mut CollectionView, With<Shortcuts>>,
) {
    let webview = trigger.event_target();
    let Ok(mut current_view) = views.get_mut(webview) else {
        return;
    };
    let view = trigger.event().payload.view;
    *current_view = view;
    let Some(space) = hierarchy.get(webview) else {
        return;
    };
    if let Ok(mut current) = spaces.get_mut(space) {
        *current = view;
    }
}

type ProjectedViews<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Ref<'static, Shortcuts>,
        Ref<'static, ProbeSequence>,
        Ref<'static, ProbeMatch>,
        Ref<'static, CollectionView>,
        Option<Ref<'static, KeyContext>>,
    ),
>;

fn publish_state(views: ProjectedViews, bindings: CanonicalBindings, mut commands: Commands) {
    let canonical_changed = bindings.changed();
    for (entity, marker, sequence, phase, collection_view, context) in &views {
        let context_changed = context.as_ref().is_some_and(Ref::is_changed);
        if !canonical_changed
            && !marker.is_changed()
            && !sequence.is_changed()
            && !phase.is_changed()
            && !collection_view.is_changed()
            && !context_changed
        {
            continue;
        }
        let context = context.as_deref().unwrap_or(KeyContext::NONE);
        let all_groups = bindings.groups(context);
        let state =
            ShortcutUiState::from((all_groups.as_slice(), &*sequence, *phase, *collection_view));
        commands.trigger(UiStateWrite::<ShortcutUiState>::from_event(entity, &state));
    }
}

fn normalize_alias(mut tasks: Query<&mut PageOpenTask, Changed<PageOpenTask>>) {
    let canonical = ShortcutPlugin::url();
    let canonical_trimmed = canonical.trim_end_matches('/');
    for mut task in &mut tasks {
        let url = task.url.trim().trim_end_matches('/');
        if url == canonical_trimmed || matches!(url, "vmux://cheatsheet" | "vmux://cheetsheet") {
            task.url = canonical.to_string();
        }
    }
}
