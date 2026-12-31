use std::mem;

use super::super::window_interaction::{
    TitlebarClicks, WindowFrame, WindowResizeDrag, WindowTitlebarGesture, WindowZoom,
};
#[cfg(test)]
use super::WindowInboxReset;
use super::WindowInputInbox;
use super::effects::WindowInputEffectsPlugin;
use super::gestures::WindowInputGesturesPlugin;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_math::prelude::*;
use bevy_window::prelude::*;
use vmux_contract::overlay::PopupDismissRequest;
use vmux_input::{PointerCapture, PointerSet, WindowGesture};

pub(crate) struct WindowInputPlugin;

impl Plugin for WindowInputPlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<WindowInputInbox>()
            .add_message::<PopupDismissRequest>()
            .add_message::<WindowInput>()
            .add_message::<WindowEffect>()
            .add_message::<WindowGestureFinished>()
            .configure_sets(
                PreUpdate,
                WindowInputSet
                    .after(PointerSet::Apply)
                    .before(PointerSet::Route),
            )
            .configure_sets(
                PreUpdate,
                (
                    WindowInputPhase::Receive,
                    WindowInputPhase::Gestures,
                    WindowInputPhase::Effects,
                    WindowInputPhase::Finish,
                )
                    .chain()
                    .in_set(WindowInputSet),
            )
            .add_systems(
                PreUpdate,
                (initialize, ApplyDeferred, cancel, receive)
                    .chain()
                    .in_set(WindowInputPhase::Receive),
            )
            .add_plugins((WindowInputGesturesPlugin, WindowInputEffectsPlugin));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct WindowInputSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum WindowInputPhase {
    Receive,
    Gestures,
    Effects,
    Finish,
}

#[derive(Message, Clone)]
pub(crate) struct WindowInput {
    pub(crate) window: Entity,
    pub(crate) token: u64,
    pub(crate) kind: WindowInputKind,
    pub(crate) frame: WindowFrame,
    pub(crate) screen: WindowFrame,
    pub(crate) cursor: Vec2,
    pub(crate) position: Vec2,
    pub(crate) minimum: Vec2,
    pub(crate) timestamp: f64,
    pub(crate) interval: f64,
    pub(crate) fullscreen: bool,
    pub(crate) preference: Option<String>,
}

#[derive(Clone, Copy)]
pub(crate) enum WindowInputKind {
    Down,
    Drag,
    Up,
    Cancel,
    LiveResizeStart,
    LiveResizeEnd,
}

#[derive(Message, Clone, Copy)]
pub(super) struct WindowEffect {
    pub(super) window: Entity,
    pub(super) token: u64,
    pub(super) gesture: WindowTitlebarGesture,
    pub(super) frame: Option<WindowFrame>,
}

#[derive(Component, Default)]
pub(super) struct WindowNativeDrag(pub(super) Option<u64>);

#[derive(Message)]
pub(super) struct WindowGestureFinished {
    pub(super) window: Entity,
    pub(super) token: u64,
    pub(super) buttons: vmux_input::PointerButtons,
}

fn initialize(
    windows: Query<Entity, (With<Window>, Without<WindowResizeDrag>)>,
    mut commands: Commands,
) {
    for window in &windows {
        commands.entity(window).insert((
            WindowResizeDrag::default(),
            TitlebarClicks::default(),
            WindowZoom::default(),
            WindowNativeDrag::default(),
        ));
    }
}

fn cancel(
    mut windows: Query<(
        &vmux_input::PointerState,
        &mut WindowResizeDrag,
        &mut TitlebarClicks,
        &mut PointerCapture,
        &mut WindowGesture,
        &mut WindowNativeDrag,
    )>,
) {
    for (pointer, mut resize, mut clicks, mut capture, mut gesture, mut drag) in &mut windows {
        if !pointer.cancelled {
            continue;
        }
        resize.active = false;
        clicks.0 = None;
        capture.claim = Default::default();
        gesture.live_resize = false;
        drag.0 = None;
    }
}

fn receive(
    inbox: NonSend<WindowInputInbox>,
    windows: Query<Entity, With<Window>>,
    mut inputs: MessageWriter<WindowInput>,
    mut dismiss: MessageWriter<PopupDismissRequest>,
) {
    let windows = windows.iter().collect::<Vec<_>>();
    let mut mailbox = inbox.borrow_mut();
    let deactivated = mem::take(&mut mailbox.deactivated);
    if deactivated {
        dismiss.write_default();
    }
    if mem::take(&mut mailbox.reset) {
        for &window in &windows {
            inputs.write(WindowInput {
                window,
                token: 0,
                kind: WindowInputKind::Cancel,
                frame: Default::default(),
                screen: Default::default(),
                cursor: Vec2::ZERO,
                position: Vec2::ZERO,
                minimum: Vec2::ONE,
                timestamp: 0.0,
                interval: 0.0,
                fullscreen: false,
                preference: None,
            });
        }
    }
    let queued = mailbox.pending.drain(..).collect::<Vec<_>>();
    for queued in queued {
        if !windows.contains(&queued.window) {
            continue;
        }
        if let Ok(input) = WindowInput::try_from((queued, &mut mailbox.handles)) {
            inputs.write(input);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NativeInputFixture {
        app: App,
        first: Entity,
        second: Entity,
    }

    impl NativeInputFixture {
        fn new() -> Self {
            let mut app = App::new();
            app.add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                bevy_input::InputPlugin,
                vmux_ecs::UiIpcPlugin,
                vmux_input::InputPlugin,
                WindowInputPlugin,
            ))
            .add_message::<bevy_window::CursorMoved>()
            .add_message::<bevy_window::WindowFocused>();
            let first = app.world_mut().spawn(Window::default()).id();
            let second = app.world_mut().spawn(Window::default()).id();
            app.update();
            Self { app, first, second }
        }

        fn input(&self, kind: WindowInputKind, token: u64, cursor: Vec2) -> WindowInput {
            WindowInput {
                window: self.first,
                token,
                kind,
                frame: WindowFrame {
                    x: 100.0,
                    y: 100.0,
                    width: 800.0,
                    height: 600.0,
                },
                screen: Default::default(),
                cursor,
                position: Vec2::ZERO,
                minimum: Vec2::new(200.0, 120.0),
                timestamp: token as f64,
                interval: 0.5,
                fullscreen: false,
                preference: None,
            }
        }
    }

    #[test]
    fn native_window_resize_preserves_same_frame_order_and_window_scope() {
        let mut fixture = NativeInputFixture::new();
        for input in [
            fixture.input(WindowInputKind::Down, 1, Vec2::splat(100.0)),
            fixture.input(WindowInputKind::Drag, 2, Vec2::new(850.0, 650.0)),
            fixture.input(WindowInputKind::Up, 3, Vec2::new(850.0, 650.0)),
        ] {
            fixture.app.world_mut().write_message(input);
        }
        fixture.app.update();
        let effects = fixture
            .app
            .world_mut()
            .resource_mut::<Messages<WindowEffect>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(effects.len(), 2);
        for effect in effects {
            assert_eq!(effect.window, fixture.first);
            assert_eq!(
                effect.frame,
                Some(WindowFrame {
                    x: 700.0,
                    y: 580.0,
                    width: 200.0,
                    height: 120.0
                })
            );
        }
        assert!(
            !fixture
                .app
                .world()
                .get::<WindowResizeDrag>(fixture.first)
                .unwrap()
                .active
        );
        assert!(
            !fixture
                .app
                .world()
                .get::<WindowResizeDrag>(fixture.second)
                .unwrap()
                .active
        );
        assert_eq!(
            fixture
                .app
                .world()
                .get::<PointerCapture>(fixture.first)
                .unwrap()
                .claim
                .owner,
            None
        );
        assert!(
            !fixture
                .app
                .world()
                .get::<WindowGesture>(fixture.first)
                .unwrap()
                .live_resize
        );
    }

    #[test]
    fn native_window_input_cancellation_releases_the_resize_owner() {
        let mut fixture = NativeInputFixture::new();
        let input = fixture.input(WindowInputKind::Down, 1, Vec2::splat(100.0));
        fixture.app.world_mut().write_message(input);
        fixture.app.update();
        assert!(
            fixture
                .app
                .world()
                .get::<WindowResizeDrag>(fixture.first)
                .unwrap()
                .active
        );
        let _ = WindowInboxReset::from((fixture.app.world().non_send::<WindowInputInbox>(), false));
        fixture.app.update();
        assert!(
            !fixture
                .app
                .world()
                .get::<WindowResizeDrag>(fixture.first)
                .unwrap()
                .active
        );
        assert_eq!(
            fixture
                .app
                .world()
                .get::<PointerCapture>(fixture.first)
                .unwrap()
                .claim
                .owner,
            None
        );
    }
}
