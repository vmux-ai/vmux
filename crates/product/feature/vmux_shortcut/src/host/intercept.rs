use crate::{RebindShortcutRequest, ShortcutProbePress};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_input::keyboard::KeyCode;
use bevy_window::Window;
use vmux_ecs::input::{NativeKeyCapture, NativeKeyInput};
use vmux_ecs::layout::stack::{CloseStackRequest, FocusedStack};
use vmux_ecs::layout::window::WindowHierarchy;
use vmux_ecs::workspace::ComputeFocusSet;
use vmux_ecs::{DomainSet, JobWake, PipelinePlugin, UiEvent};

use super::inspector::{ProbeMatch, ProbePendingAt, ProbeSequence};
use super::{RebindCapture, Shortcuts};

pub(super) struct ShortcutInterceptPlugin;

impl Plugin for ShortcutInterceptPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_systems(
                Update,
                sync_capture
                    .in_set(ShortcutCaptureSet)
                    .after(ComputeFocusSet)
                    .run_if(any_with_component::<ShortcutCapture>),
            )
            .add_systems(
                Update,
                capture_native_keys
                    .in_set(DomainSet::Domain)
                    .run_if(on_message::<NativeKeyInput>),
            );
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct CloseArm(Option<i64>);

const CLOSE_ARM_WINDOW_MS: i64 = 1_000;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ShortcutCapture {
    released: bool,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShortcutCaptureSet;

#[derive(SystemParam)]
pub(super) struct ShortcutCaptureFocus<'w, 's> {
    views: Query<'w, 's, (Entity, &'static ChildOf), With<Shortcuts>>,
    hierarchy: WindowHierarchy<'w, 's>,
    windows: Query<'w, 's, &'static Window>,
    focus: FocusedStack<'w, 's>,
}

impl ShortcutCaptureFocus<'_, '_> {
    fn holds(&self, webview: Entity) -> bool {
        let Ok((_, parent)) = self.views.get(webview) else {
            return false;
        };
        if self.focus.stack != Some(parent.parent()) {
            return false;
        }
        let Some(window) = self.hierarchy.get(webview) else {
            return false;
        };
        self.windows
            .get(window)
            .is_ok_and(|window| window.visible && window.focused)
    }

    fn active(&self) -> Option<Entity> {
        self.views
            .iter()
            .find_map(|(webview, _)| self.holds(webview).then_some(webview))
    }
}

fn sync_capture(
    focus: ShortcutCaptureFocus,
    mut captures: Query<(
        Entity,
        Has<NativeKeyCapture>,
        &mut ShortcutCapture,
        &mut CloseArm,
    )>,
    mut commands: Commands,
) {
    let next = focus.active();
    for (entity, active, mut capture, mut close_arm) in &mut captures {
        let focused = next == Some(entity);
        if !focused {
            capture.released = false;
        }
        let should_capture = focused && !capture.released;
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
    mut inputs: MessageReader<NativeKeyInput>,
    mut captures: Query<
        (
            Entity,
            &mut ShortcutCapture,
            &mut CloseArm,
            &mut ProbeSequence,
            &mut ProbeMatch,
            &mut ProbePendingAt,
            &mut RebindCapture,
            &ChildOf,
        ),
        With<NativeKeyCapture>,
    >,
    mut close_requests: MessageWriter<CloseStackRequest>,
    wake: Option<Res<JobWake>>,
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
        parent,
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
                commands.trigger(UiEvent {
                    page: target,
                    payload: RebindShortcutRequest {
                        command_id: rebind_target.command_id,
                        strokes: vec![crate::ShortcutStroke::from(input)],
                        scope: rebind_target.scope,
                    },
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
            close_requests.write(CloseStackRequest::by_user(parent.parent()));
            if let Some(wake) = wake.as_deref() {
                wake.0.wake_by_ref();
            }
            continue;
        }
        commands.trigger(ShortcutProbePress {
            target,
            stroke: crate::ShortcutStroke::from(input),
            pressed_at_ms: input.pressed_at_ms,
        });
    }
}
