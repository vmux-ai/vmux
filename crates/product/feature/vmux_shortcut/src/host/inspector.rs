use crate::{
    ShortcutProbeClearRequest, ShortcutProbePress, ShortcutProbePressRequest, ShortcutStroke,
};
use bevy::prelude::*;
use bevy_cef::prelude::UiInput;
use vmux_command::KeyContext;
use vmux_ecs::UnixMillis;

use super::{CanonicalBindings, Shortcuts};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ProbeExpireSet;

pub(super) struct ShortcutProbePlugin;

impl Plugin for ShortcutProbePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(probe_press_request)
            .add_observer(probe_clear_request)
            .add_observer(probe_press)
            .add_systems(Update, expire_probe.in_set(ProbeExpireSet));
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ProbeSequence(pub(super) Vec<ShortcutStroke>);

fn same_press(left: &ShortcutStroke, right: &ShortcutStroke) -> bool {
    left.code == right.code
        && left.ctrl == right.ctrl
        && left.shift == right.shift
        && left.alt == right.alt
        && left.super_key == right.super_key
}

fn after_prefix(stroke: &ShortcutStroke, prefix: &ShortcutStroke) -> ShortcutStroke {
    let mut next = stroke.clone();
    next.ctrl &= !prefix.ctrl;
    next.alt &= !prefix.alt;
    next.super_key &= !prefix.super_key;
    next
}

pub(super) fn sequence_starts_with(
    strokes: &[ShortcutStroke],
    sequence: &[ShortcutStroke],
) -> bool {
    sequence.len() <= strokes.len()
        && strokes
            .iter()
            .zip(sequence)
            .all(|(expected, actual)| same_press(expected, actual))
}

pub(super) fn sequence_matches(strokes: &[ShortcutStroke], sequence: &[ShortcutStroke]) -> bool {
    strokes.len() == sequence.len() && sequence_starts_with(strokes, sequence)
}

fn is_plain_escape(stroke: &ShortcutStroke) -> bool {
    stroke.code == "Escape" && !stroke.ctrl && !stroke.shift && !stroke.alt && !stroke.super_key
}

pub(super) fn sequence_accepts(
    sequence: &ProbeSequence,
    phase: ProbeMatch,
    shortcut: &crate::ShortcutBinding,
) -> bool {
    if sequence.0.is_empty() {
        return true;
    }
    if phase == ProbeMatch::Missed {
        return false;
    }
    if !phase_is_contextual(phase) && !shortcut.resolves {
        return false;
    }
    if phase_is_pending(phase) {
        sequence_starts_with(&shortcut.strokes, &sequence.0)
    } else {
        sequence_matches(&shortcut.strokes, &sequence.0)
    }
}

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

pub(super) fn phase_is_pending(phase: ProbeMatch) -> bool {
    matches!(phase, ProbeMatch::Pending | ProbeMatch::PendingContextual)
}

pub(super) fn phase_is_contextual(phase: ProbeMatch) -> bool {
    matches!(
        phase,
        ProbeMatch::PendingContextual | ProbeMatch::Contextual
    )
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ProbePendingAt(pub(super) Option<i64>);

fn pending_expired(pending_at: ProbePendingAt, now: i64, timeout_ms: u64) -> bool {
    pending_at.0.is_some_and(|started| {
        now >= started.saturating_add(timeout_ms.min(i64::MAX as u64) as i64)
    })
}

fn pending_exceeded(pending_at: ProbePendingAt, pressed_at_ms: i64, timeout_ms: u64) -> bool {
    pending_at.0.is_some_and(|started| {
        pressed_at_ms > started.saturating_add(timeout_ms.min(i64::MAX as u64) as i64)
    })
}

fn probe_press_request(
    trigger: On<UiInput<ShortcutProbePressRequest>>,
    views: Query<(), With<Shortcuts>>,
    mut commands: Commands,
) {
    let webview = trigger.event_target();
    if !views.contains(webview) {
        return;
    }
    commands.trigger(ShortcutProbePress {
        target: webview,
        stroke: trigger.event().payload.stroke.clone(),
        pressed_at_ms: UnixMillis::now().0,
    });
}

fn probe_clear_request(
    trigger: On<UiInput<ShortcutProbeClearRequest>>,
    mut views: Query<(&mut ProbeSequence, &mut ProbeMatch, &mut ProbePendingAt), With<Shortcuts>>,
) {
    let Ok((mut sequence, mut phase, mut pending_at)) = views.get_mut(trigger.event_target())
    else {
        return;
    };
    sequence.0.clear();
    *phase = ProbeMatch::Idle;
    pending_at.0 = None;
}

fn probe_press(
    trigger: On<ShortcutProbePress>,
    mut views: Query<
        (
            &mut ProbeSequence,
            &mut ProbeMatch,
            &mut ProbePendingAt,
            Option<&KeyContext>,
        ),
        With<Shortcuts>,
    >,
    bindings: CanonicalBindings,
) {
    let Ok((mut sequence, mut phase, mut pending_at, context)) =
        views.get_mut(trigger.event_target())
    else {
        return;
    };
    let stroke = &trigger.event().stroke;
    let pressed_at_ms = trigger.event().pressed_at_ms;
    if is_plain_escape(stroke) {
        sequence.0.clear();
        *phase = ProbeMatch::Idle;
        pending_at.0 = None;
        return;
    }
    let timeout_ms = bindings.chord_timeout_ms();
    if phase_is_pending(*phase) && pending_exceeded(*pending_at, pressed_at_ms, timeout_ms) {
        sequence.0.clear();
        *phase = ProbeMatch::Idle;
        pending_at.0 = None;
    }
    let context = context.unwrap_or(KeyContext::NONE);
    let was_pending = phase_is_pending(*phase);
    let candidate = if was_pending {
        let second = after_prefix(stroke, &sequence.0[0]);
        vec![sequence.0[0].clone(), second]
    } else {
        vec![stroke.clone()]
    };
    let groups = bindings.groups(context);
    if let Some((resolved, next_phase)) = super::resolve_groups(&groups, &candidate) {
        sequence.0 = resolved;
        *phase = next_phase;
        pending_at.0 = phase_is_pending(next_phase).then_some(pressed_at_ms);
        return;
    }
    if was_pending
        && let Some((resolved, next_phase)) =
            super::resolve_groups(&groups, std::slice::from_ref(stroke))
    {
        sequence.0 = resolved;
        *phase = next_phase;
        pending_at.0 = phase_is_pending(next_phase).then_some(pressed_at_ms);
        return;
    }
    sequence.0 = vec![stroke.clone()];
    *phase = ProbeMatch::Missed;
    pending_at.0 = None;
}

fn expire_probe(
    mut views: Query<(&mut ProbeSequence, &mut ProbeMatch, &mut ProbePendingAt), With<Shortcuts>>,
    bindings: CanonicalBindings,
) {
    let now = UnixMillis::now().0;
    let timeout_ms = bindings.chord_timeout_ms();
    for (mut sequence, mut phase, mut pending_at) in &mut views {
        if !phase_is_pending(*phase) || !pending_expired(*pending_at, now, timeout_ms) {
            continue;
        }
        sequence.0.clear();
        *phase = ProbeMatch::Idle;
        pending_at.0 = None;
    }
}
