use std::slice;
use std::time::Duration;

use crate::overrides::ShortcutOverridesDocument;
use crate::{
    ShortcutProbeClearRequest, ShortcutProbePress, ShortcutProbePressRequest, ShortcutStroke,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached};
use vmux_ecs::{UiEvent, UnixMillis};
use vmux_i18n::Locale;
use vmux_manifest::command::{CommandDefinition, KeyContext, Keymap, ResolvedLocale};

use super::projection::ProjectedCatalog;
use super::{GroupResolver, Shortcuts};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ProbeExpireSet;

struct ProbeExpireDeadline;

pub(super) struct ShortcutProbePlugin;

impl Plugin for ShortcutProbePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<ProbeExpireDeadline>::default())
            .add_observer(probe_press_request)
            .add_observer(probe_clear_request)
            .add_observer(probe_press)
            .add_observer(on_probe_deadline)
            .add_systems(Update, expire_probe.in_set(ProbeExpireSet));
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ProbeSequence(pub(super) Vec<ShortcutStroke>);

pub(super) struct ProbeEval<'a>(pub(super) &'a [ShortcutStroke]);

impl ProbeEval<'_> {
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

    pub(super) fn starts_with(&self, sequence: &[ShortcutStroke]) -> bool {
        sequence.len() <= self.0.len()
            && self
                .0
                .iter()
                .zip(sequence)
                .all(|(expected, actual)| Self::same_press(expected, actual))
    }

    pub(super) fn matches(&self, sequence: &[ShortcutStroke]) -> bool {
        self.0.len() == sequence.len() && self.starts_with(sequence)
    }

    fn is_plain_escape(stroke: &ShortcutStroke) -> bool {
        stroke.code == "Escape" && !stroke.ctrl && !stroke.shift && !stroke.alt && !stroke.super_key
    }

    pub(super) fn accepts(&self, phase: ProbeMatch, shortcut: &crate::ShortcutBinding) -> bool {
        if self.0.is_empty() {
            return true;
        }
        if phase == ProbeMatch::Missed {
            return false;
        }
        if !Self::is_contextual(phase) && !shortcut.resolves {
            return false;
        }
        let target = ProbeEval(&shortcut.strokes);
        if Self::is_pending(phase) {
            target.starts_with(self.0)
        } else {
            target.matches(self.0)
        }
    }

    pub(super) fn is_pending(phase: ProbeMatch) -> bool {
        matches!(phase, ProbeMatch::Pending | ProbeMatch::PendingContextual)
    }

    pub(super) fn is_contextual(phase: ProbeMatch) -> bool {
        matches!(
            phase,
            ProbeMatch::PendingContextual | ProbeMatch::Contextual
        )
    }

    fn expired(pending_at: ProbePendingAt, now: i64, timeout_ms: u64) -> bool {
        pending_at.0.is_some_and(|started| {
            now >= started.saturating_add(timeout_ms.min(i64::MAX as u64) as i64)
        })
    }

    fn exceeded(pending_at: ProbePendingAt, pressed_at_ms: i64, timeout_ms: u64) -> bool {
        pending_at.0.is_some_and(|started| {
            pressed_at_ms > started.saturating_add(timeout_ms.min(i64::MAX as u64) as i64)
        })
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

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ProbePendingAt(pub(super) Option<i64>);

fn probe_press_request(
    trigger: On<UiEvent<ShortcutProbePressRequest>>,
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
    trigger: On<UiEvent<ShortcutProbeClearRequest>>,
    mut views: Query<(&mut ProbeSequence, &mut ProbeMatch, &mut ProbePendingAt), With<Shortcuts>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((mut sequence, mut phase, mut pending_at)) = views.get_mut(entity) else {
        return;
    };
    sequence.0.clear();
    *phase = ProbeMatch::Idle;
    pending_at.0 = None;
    commands
        .entity(entity)
        .remove::<Deadline<ProbeExpireDeadline>>();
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
    keymaps: Query<Ref<Keymap>>,
    definitions: Query<Ref<CommandDefinition>>,
    locales: Query<Ref<ResolvedLocale>>,
    overrides: Query<Ref<ShortcutOverridesDocument>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((mut sequence, mut phase, mut pending_at, context)) = views.get_mut(entity) else {
        return;
    };
    let stroke = &trigger.event().stroke;
    let pressed_at_ms = trigger.event().pressed_at_ms;
    if ProbeEval::is_plain_escape(stroke) {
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
    if ProbeEval::is_pending(*phase) && ProbeEval::exceeded(*pending_at, pressed_at_ms, timeout_ms)
    {
        sequence.0.clear();
        *phase = ProbeMatch::Idle;
        pending_at.0 = None;
    }
    let context = context.unwrap_or(KeyContext::NONE);
    let was_pending = ProbeEval::is_pending(*phase);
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
    let resolver = GroupResolver(&groups);
    let resolved_outcome = if was_pending {
        let exact = vec![sequence.0[0].clone(), stroke.clone()];
        let stripped = vec![
            sequence.0[0].clone(),
            ProbeEval::after_prefix(stroke, &sequence.0[0]),
        ];
        resolver
            .resolve(&exact)
            .or_else(|| resolver.resolve(&stripped))
            .or_else(|| resolver.resolve(slice::from_ref(stroke)))
    } else {
        resolver.resolve(slice::from_ref(stroke))
    };
    if let Some((resolved, next_phase)) = resolved_outcome {
        sequence.0 = resolved;
        *phase = next_phase;
        let is_pending = ProbeEval::is_pending(next_phase);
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
    mut views: Query<(&mut ProbeSequence, &mut ProbeMatch, &mut ProbePendingAt), With<Shortcuts>>,
) {
    let Ok((mut sequence, mut phase, mut pending_at)) = views.get_mut(trigger.entity) else {
        return;
    };
    if !ProbeEval::is_pending(*phase) {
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
        With<Shortcuts>,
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
        if !ProbeEval::is_pending(*phase) || !ProbeEval::expired(*pending_at, now, timeout_ms) {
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
