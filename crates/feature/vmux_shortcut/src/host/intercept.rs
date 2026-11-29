use crate::ShortcutProbePress;
use bevy::ecs::system::SystemParam;
use bevy::input::keyboard::KeyCode;
use bevy::prelude::*;
use bevy::winit::EventLoopProxyWrapper;
use vmux_ecs::workspace::ComputeFocusSet;
use vmux_input::{NativeKeyCapture, NativeKeyInput, NativeKeyInputSet};
use vmux_layout::stack::{CloseStackRequest, FocusedStack};
use vmux_layout::window::WindowHierarchy;
use vmux_runner::WinitWake;

use super::inspector::{ProbeMatch, ProbePendingAt, ProbeSequence};
use super::{CanonicalBindings, Shortcuts};

pub(super) struct ShortcutInterceptPlugin;

impl Plugin for ShortcutInterceptPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            sync_capture
                .in_set(ShortcutCaptureSet)
                .after(ComputeFocusSet),
        )
        .add_systems(Update, capture_native_keys.after(NativeKeyInputSet));
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct CloseArm(Option<i64>);

impl CloseArm {
    const WINDOW_MS: i64 = 1_000;

    fn arm_or_close(&mut self, input: &NativeKeyInput) -> bool {
        let closes = input.key == Some(KeyCode::KeyW)
            && input.modifiers.super_key
            && !input.modifiers.ctrl
            && !input.modifiers.shift
            && !input.modifiers.alt;
        if !closes {
            self.0 = None;
            return false;
        }
        let Some(armed_at) = self.0.replace(input.pressed_at_ms) else {
            return false;
        };
        if input.pressed_at_ms.saturating_sub(armed_at) > Self::WINDOW_MS {
            return false;
        }
        self.0 = None;
        true
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ShortcutCapture;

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
    mut captures: Query<(Entity, Has<NativeKeyCapture>, &mut CloseArm), With<ShortcutCapture>>,
    mut commands: Commands,
) {
    let next = focus.active();
    for (entity, active, mut close_arm) in &mut captures {
        let should_capture = next == Some(entity);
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

type NativeCaptures<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut CloseArm,
        &'static mut ProbeSequence,
        &'static mut ProbeMatch,
        &'static mut ProbePendingAt,
        &'static ChildOf,
    ),
    (With<ShortcutCapture>, With<NativeKeyCapture>),
>;

fn capture_native_keys(
    mut inputs: MessageReader<NativeKeyInput>,
    mut captures: NativeCaptures,
    mut close_requests: MessageWriter<CloseStackRequest>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    let Some((target, mut close_arm, mut sequence, mut phase, mut pending_at, parent)) =
        captures.iter_mut().next()
    else {
        inputs.clear();
        return;
    };
    for input in inputs.read() {
        if !input.captured || input.repeat {
            continue;
        }
        if input.releases_capture() {
            close_arm.0 = None;
            commands.entity(target).remove::<NativeKeyCapture>();
            continue;
        }
        if close_arm.arm_or_close(input) {
            sequence.0.clear();
            *phase = ProbeMatch::Idle;
            pending_at.0 = None;
            {
                let _wake = WinitWake::beside(proxy.as_deref());
                close_requests.write(CloseStackRequest::by_user(parent.parent()));
            }
            continue;
        }
        commands.trigger(ShortcutProbePress::new(
            target,
            CanonicalBindings::stroke_from_native_input(input),
            input.pressed_at_ms,
        ));
    }
}
