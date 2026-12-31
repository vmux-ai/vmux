use std::slice;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached};
use vmux_ecs::{UiIpcSet, UnixMillis};
use vmux_i18n::Locale;
use vmux_manifest::command::{CommandDefinition, KeyContext, Keymap, ResolvedLocale};

use super::CatalogView;
use super::projection::ProjectedCatalog;
use crate::overrides::OverridesDocument;
use crate::{BindingView, Group, ProbePress, Stroke};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ProbeExpireSet;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ProbePressRequest {
    pub target: Entity,
    pub stroke: Stroke,
    pub pressed_at_ms: Option<i64>,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProbeClearRequest {
    pub target: Entity,
}

struct ProbeExpireDeadline;

pub(super) struct ShortcutProbePlugin;

impl Plugin for ShortcutProbePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<ProbeExpireDeadline>::default())
            .add_message::<ProbePressRequest>()
            .add_message::<ProbeClearRequest>()
            .add_observer(probe_press)
            .add_observer(on_probe_deadline)
            .add_systems(
                Update,
                (apply_probe_press_request, apply_probe_clear_request)
                    .chain()
                    .after(UiIpcSet::Dispatch)
                    .before(ProbeExpireSet),
            )
            .add_systems(Update, expire_probe.in_set(ProbeExpireSet));
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ProbeSequence(pub(super) Vec<Stroke>);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ProbeMatch {
    #[default]
    Idle,
    Pending,
    PendingContextual,
    Direct,
    Contextual,
    Missed,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ProbePendingAt(pub(super) Option<i64>);

struct SamePress<'a>(&'a Stroke, &'a Stroke);

impl From<SamePress<'_>> for bool {
    fn from(SamePress(left, right): SamePress<'_>) -> Self {
        left.code == right.code
            && left.ctrl == right.ctrl
            && left.shift == right.shift
            && left.alt == right.alt
            && left.super_key == right.super_key
    }
}

struct StrippedStroke<'a>(&'a Stroke, &'a Stroke);

impl From<StrippedStroke<'_>> for Stroke {
    fn from(StrippedStroke(stroke, prefix): StrippedStroke<'_>) -> Self {
        let mut next = stroke.clone();
        next.ctrl &= !prefix.ctrl;
        next.alt &= !prefix.alt;
        next.super_key &= !prefix.super_key;
        next
    }
}

pub(super) struct SequenceStartsWith<'a>(pub(super) &'a [Stroke], pub(super) &'a [Stroke]);

impl From<SequenceStartsWith<'_>> for bool {
    fn from(SequenceStartsWith(target, sequence): SequenceStartsWith<'_>) -> Self {
        sequence.len() <= target.len()
            && target
                .iter()
                .zip(sequence)
                .all(|(expected, actual)| bool::from(SamePress(expected, actual)))
    }
}

pub(super) struct SequenceMatches<'a>(pub(super) &'a [Stroke], pub(super) &'a [Stroke]);

impl From<SequenceMatches<'_>> for bool {
    fn from(SequenceMatches(target, sequence): SequenceMatches<'_>) -> Self {
        target.len() == sequence.len() && bool::from(SequenceStartsWith(target, sequence))
    }
}

pub(super) struct ProbeAccepts<'a>(
    pub(super) &'a [Stroke],
    pub(super) ProbeMatch,
    pub(super) &'a BindingView,
);

impl From<ProbeAccepts<'_>> for bool {
    fn from(ProbeAccepts(sequence, phase, shortcut): ProbeAccepts<'_>) -> Self {
        if sequence.is_empty() {
            return true;
        }
        if phase == ProbeMatch::Missed {
            return false;
        }
        let contextual = matches!(
            phase,
            ProbeMatch::PendingContextual | ProbeMatch::Contextual
        );
        if !contextual && !shortcut.resolves {
            return false;
        }
        let pending = matches!(phase, ProbeMatch::Pending | ProbeMatch::PendingContextual);
        if pending {
            bool::from(SequenceStartsWith(&shortcut.strokes, sequence))
        } else {
            bool::from(SequenceMatches(&shortcut.strokes, sequence))
        }
    }
}

struct ProbeResolution<'a>(&'a [Group], &'a [Stroke]);

impl From<ProbeResolution<'_>> for Option<(Vec<Stroke>, ProbeMatch)> {
    fn from(ProbeResolution(groups, sequence): ProbeResolution<'_>) -> Self {
        for group in groups {
            for entry in &group.entries {
                for shortcut in &entry.shortcuts {
                    if shortcut.resolves
                        && shortcut.strokes.len() > sequence.len()
                        && bool::from(SequenceStartsWith(&shortcut.strokes, sequence))
                    {
                        return Some((
                            shortcut.strokes[..sequence.len()].to_vec(),
                            ProbeMatch::Pending,
                        ));
                    }
                }
            }
        }
        for group in groups {
            for entry in &group.entries {
                for shortcut in &entry.shortcuts {
                    if shortcut.resolves && bool::from(SequenceMatches(&shortcut.strokes, sequence))
                    {
                        return Some((shortcut.strokes.clone(), ProbeMatch::Direct));
                    }
                }
            }
        }
        for group in groups {
            for entry in &group.entries {
                for shortcut in &entry.shortcuts {
                    if shortcut.strokes.len() > sequence.len()
                        && bool::from(SequenceStartsWith(&shortcut.strokes, sequence))
                    {
                        return Some((
                            shortcut.strokes[..sequence.len()].to_vec(),
                            ProbeMatch::PendingContextual,
                        ));
                    }
                }
            }
        }
        for group in groups {
            for entry in &group.entries {
                for shortcut in &entry.shortcuts {
                    if bool::from(SequenceMatches(&shortcut.strokes, sequence)) {
                        return Some((shortcut.strokes.clone(), ProbeMatch::Contextual));
                    }
                }
            }
        }
        None
    }
}

fn apply_probe_press_request(
    mut requests: PopulatedMessageReader<ProbePressRequest>,
    views: Query<(), With<CatalogView>>,
    mut commands: Commands,
) {
    let now = UnixMillis::now().0;
    for request in requests.read() {
        if !views.contains(request.target) {
            continue;
        }
        commands.trigger(ProbePress {
            target: request.target,
            stroke: request.stroke.clone(),
            pressed_at_ms: request.pressed_at_ms.unwrap_or(now),
        });
    }
}

fn apply_probe_clear_request(
    mut requests: PopulatedMessageReader<ProbeClearRequest>,
    mut views: Query<(&mut ProbeSequence, &mut ProbeMatch, &mut ProbePendingAt), With<CatalogView>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok((mut sequence, mut phase, mut pending_at)) = views.get_mut(request.target) else {
            continue;
        };
        sequence.0.clear();
        *phase = ProbeMatch::Idle;
        pending_at.0 = None;
        commands
            .entity(request.target)
            .remove::<Deadline<ProbeExpireDeadline>>();
    }
}

fn probe_press(
    trigger: On<ProbePress>,
    mut views: Query<
        (
            &mut ProbeSequence,
            &mut ProbeMatch,
            &mut ProbePendingAt,
            Option<&KeyContext>,
        ),
        With<CatalogView>,
    >,
    keymaps: Query<Ref<Keymap>>,
    definitions: Query<Ref<CommandDefinition>>,
    locales: Query<Ref<ResolvedLocale>>,
    overrides: Query<Ref<OverridesDocument>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((mut sequence, mut phase, mut pending_at, context)) = views.get_mut(entity) else {
        return;
    };
    let stroke = &trigger.event().stroke;
    let pressed_at_ms = trigger.event().pressed_at_ms;
    let is_plain_escape = stroke.code == "Escape"
        && !stroke.ctrl
        && !stroke.shift
        && !stroke.alt
        && !stroke.super_key;
    if is_plain_escape {
        sequence.0.clear();
        *phase = ProbeMatch::Idle;
        pending_at.0 = None;
        commands
            .entity(entity)
            .remove::<Deadline<ProbeExpireDeadline>>();
        return;
    }
    let timeout_ms = keymaps
        .single()
        .map(|keymap| keymap.chord_timeout_ms)
        .unwrap_or_default();
    let exceeded = pending_at.0.is_some_and(|started| {
        pressed_at_ms > started.saturating_add(timeout_ms.min(i64::MAX as u64) as i64)
    });
    if matches!(*phase, ProbeMatch::Pending | ProbeMatch::PendingContextual) && exceeded {
        sequence.0.clear();
        *phase = ProbeMatch::Idle;
        pending_at.0 = None;
    }
    let context = context.unwrap_or(KeyContext::NONE);
    let was_pending = matches!(*phase, ProbeMatch::Pending | ProbeMatch::PendingContextual);
    let groups = match keymaps.single() {
        Ok(keymap) => {
            let locale = locales
                .iter()
                .next()
                .map(|locale| locale.0.clone())
                .unwrap_or_else(Locale::preferred);
            let definition_refs = definitions.iter().collect::<Vec<_>>();
            let override_doc = overrides.single().ok();
            ProjectedCatalog::from((
                &*keymap,
                definition_refs.as_slice(),
                &locale,
                override_doc.as_deref(),
                context,
            ))
            .groups
        }
        Err(_) => Vec::new(),
    };
    let resolved_outcome: Option<(Vec<Stroke>, ProbeMatch)> = if was_pending {
        let exact = vec![sequence.0[0].clone(), stroke.clone()];
        let stripped = vec![
            sequence.0[0].clone(),
            Stroke::from(StrippedStroke(stroke, &sequence.0[0])),
        ];
        Option::from(ProbeResolution(groups.as_slice(), exact.as_slice()))
            .or_else(|| Option::from(ProbeResolution(groups.as_slice(), stripped.as_slice())))
            .or_else(|| Option::from(ProbeResolution(groups.as_slice(), slice::from_ref(stroke))))
    } else {
        Option::from(ProbeResolution(groups.as_slice(), slice::from_ref(stroke)))
    };
    if let Some((resolved, next_phase)) = resolved_outcome {
        sequence.0 = resolved;
        *phase = next_phase;
        let is_pending = matches!(
            next_phase,
            ProbeMatch::Pending | ProbeMatch::PendingContextual
        );
        pending_at.0 = is_pending.then_some(pressed_at_ms);
        if is_pending {
            if let Some(clock) = clock.as_deref() {
                commands
                    .entity(entity)
                    .insert(Deadline::<ProbeExpireDeadline>::after(
                        clock,
                        Duration::from_millis(timeout_ms),
                    ));
            }
        } else {
            commands
                .entity(entity)
                .remove::<Deadline<ProbeExpireDeadline>>();
        }
        return;
    }
    sequence.0 = vec![stroke.clone()];
    *phase = ProbeMatch::Missed;
    pending_at.0 = None;
    commands
        .entity(entity)
        .remove::<Deadline<ProbeExpireDeadline>>();
}

fn on_probe_deadline(
    trigger: On<DeadlineReached<ProbeExpireDeadline>>,
    mut views: Query<(&mut ProbeSequence, &mut ProbeMatch, &mut ProbePendingAt), With<CatalogView>>,
) {
    let Ok((mut sequence, mut phase, mut pending_at)) = views.get_mut(trigger.entity) else {
        return;
    };
    if !matches!(*phase, ProbeMatch::Pending | ProbeMatch::PendingContextual) {
        return;
    }
    sequence.0.clear();
    *phase = ProbeMatch::Idle;
    pending_at.0 = None;
}

fn expire_probe(
    mut views: Populated<
        (
            Entity,
            &mut ProbeSequence,
            &mut ProbeMatch,
            &mut ProbePendingAt,
        ),
        With<CatalogView>,
    >,
    keymaps: Query<&Keymap>,
    mut commands: Commands,
) {
    let now = UnixMillis::now().0;
    let timeout_ms = keymaps
        .single()
        .map(|keymap| keymap.chord_timeout_ms)
        .unwrap_or_default();
    for (entity, mut sequence, mut phase, mut pending_at) in &mut views {
        let expired = pending_at.0.is_some_and(|started| {
            now >= started.saturating_add(timeout_ms.min(i64::MAX as u64) as i64)
        });
        if !matches!(*phase, ProbeMatch::Pending | ProbeMatch::PendingContextual) || !expired {
            continue;
        }
        sequence.0.clear();
        *phase = ProbeMatch::Idle;
        pending_at.0 = None;
        commands
            .entity(entity)
            .remove::<Deadline<ProbeExpireDeadline>>();
    }
}
