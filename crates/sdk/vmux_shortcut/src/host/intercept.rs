use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_input::keyboard::KeyCode;
use vmux_ecs::input::{
    CaptureFocus, CloseViewRequest, KeyCaptureSet, NativeKeyCapture, NativeKeyInput,
};
use vmux_ecs::{DomainSet, PipelinePlugin};

use super::RebindCapture;
use super::inspector::{ProbeMatch, ProbePendingAt, ProbeSequence};
use crate::overrides::RebindRequest;
use crate::{ProbePress, Stroke};

pub use vmux_ecs::input::KeyCaptureSet as ShortcutCaptureSet;

const CLOSE_ARM_WINDOW_MS: i64 = 1_000;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct CloseArm(Option<i64>);

pub(super) struct ShortcutInterceptPlugin;

impl Plugin for ShortcutInterceptPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_message::<CloseViewRequest>()
            .add_systems(Update, sync_capture.in_set(KeyCaptureSet))
            .add_systems(Update, capture_native_keys.in_set(DomainSet::Domain));
    }
}

fn sync_capture(
    mut captures: Populated<(
        Entity,
        Has<NativeKeyCapture>,
        &mut CaptureFocus,
        &mut CloseArm,
    )>,
    mut commands: Commands,
) {
    for (entity, active, mut capture, mut close_arm) in &mut captures {
        if !capture.focused {
            capture.released = false;
        }
        let should_capture = capture.focused && !capture.released;
        if active == should_capture {
            continue;
        }
        if should_capture {
            commands.entity(entity).insert(NativeKeyCapture);
        } else {
            close_arm.0 = None;
            commands.entity(entity).remove::<NativeKeyCapture>();
        }
    }
}

fn capture_native_keys(
    mut inputs: PopulatedMessageReader<NativeKeyInput>,
    mut captures: Query<
        (
            Entity,
            &mut CaptureFocus,
            &mut CloseArm,
            &mut ProbeSequence,
            &mut ProbeMatch,
            &mut ProbePendingAt,
            &mut RebindCapture,
        ),
        With<NativeKeyCapture>,
    >,
    mut rebinds: MessageWriter<RebindRequest>,
    mut close_requests: MessageWriter<CloseViewRequest>,
    mut commands: Commands,
) {
    let Some((
        target,
        mut capture,
        mut close_arm,
        mut sequence,
        mut phase,
        mut pending_at,
        mut rebind,
    )) = captures.iter_mut().next()
    else {
        inputs.clear();
        return;
    };
    for input in inputs.read() {
        if !input.captured || input.repeat {
            continue;
        }
        if let Some(rebind_target) = rebind.0.take() {
            close_arm.0 = None;
            let is_escape = input.key == Some(KeyCode::Escape)
                && !input.modifiers.ctrl
                && !input.modifiers.shift
                && !input.modifiers.alt
                && !input.modifiers.super_key;
            if !is_escape {
                rebinds.write(RebindRequest {
                    target: Some(target),
                    command_id: rebind_target.command_id,
                    strokes: vec![Stroke::from(input)],
                    scope: rebind_target.scope,
                });
            }
            continue;
        }
        if input.key == Some(KeyCode::Tab)
            && !input.modifiers.ctrl
            && !input.modifiers.alt
            && !input.modifiers.super_key
        {
            close_arm.0 = None;
            capture.released = true;
            commands.entity(target).remove::<NativeKeyCapture>();
            break;
        }
        let is_close_key = input.key == Some(KeyCode::KeyW)
            && input.modifiers.super_key
            && !input.modifiers.ctrl
            && !input.modifiers.shift
            && !input.modifiers.alt;
        let close_now = if !is_close_key {
            close_arm.0 = None;
            false
        } else if let Some(armed_at) = close_arm.0.replace(input.pressed_at_ms)
            && input.pressed_at_ms.saturating_sub(armed_at) <= CLOSE_ARM_WINDOW_MS
        {
            close_arm.0 = None;
            true
        } else {
            false
        };
        if close_now {
            sequence.0.clear();
            *phase = ProbeMatch::Idle;
            pending_at.0 = None;
            close_requests.write(CloseViewRequest { target });
            continue;
        }
        commands.trigger(ProbePress {
            target,
            stroke: Stroke::from(input),
            pressed_at_ms: input.pressed_at_ms,
        });
    }
}
