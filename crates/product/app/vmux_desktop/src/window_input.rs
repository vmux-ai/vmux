use crate::platform::{WindowInputInbox, WindowInputInboxOps};
use crate::window_interaction::{
    TitlebarClicks, TitlebarClicksControl, WindowFrame, WindowResizeDrag, WindowTitlebarGesture,
    WindowZoom,
};
use bevy::prelude::*;
use effects::WindowInputEffectsPlugin;
use gestures::WindowInputGesturesPlugin;
use vmux_input::{PointerCapture, PointerSet, WindowGesture};

mod effects;
mod gestures;

pub(super) struct WindowInputPlugin;

impl Plugin for WindowInputPlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<WindowInputInbox>()
            .add_message::<vmux_ecs::overlay::PopupDismissRequest>()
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
enum WindowInputPhase {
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
struct WindowEffect {
    window: Entity,
    token: u64,
    gesture: WindowTitlebarGesture,
    frame: Option<WindowFrame>,
}

#[derive(Component, Default)]
struct WindowNativeDrag(Option<u64>);

#[derive(Message)]
struct WindowGestureFinished {
    window: Entity,
    token: u64,
    buttons: bevy_cef::core::prelude::NativeMouseButtons,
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
        TitlebarClicksControl(&mut clicks).forget();
        vmux_input::PointerCaptureMut(&mut capture).clear();
        gesture.live_resize = false;
        drag.0 = None;
    }
}

fn receive(
    inbox: NonSend<WindowInputInbox>,
    windows: Query<Entity, With<Window>>,
    mut inputs: MessageWriter<WindowInput>,
    mut dismiss: MessageWriter<vmux_ecs::overlay::PopupDismissRequest>,
) {
    let windows = windows.iter().collect::<Vec<_>>();
    let (messages, deactivated) = inbox.drain(&windows);
    if deactivated {
        dismiss.write_default();
    }
    for input in messages {
        inputs.write(input);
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
                MinimalPlugins,
                bevy::input::InputPlugin,
                vmux_input::PointerPlugin,
                WindowInputPlugin,
            ))
            .add_message::<bevy::window::CursorMoved>()
            .add_message::<bevy::window::WindowFocused>();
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
                screen: default(),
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
            vmux_input::PointerCaptureRef(
                fixture
                    .app
                    .world()
                    .get::<PointerCapture>(fixture.first)
                    .unwrap()
            )
            .owner(),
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
        fixture
            .app
            .world()
            .non_send::<WindowInputInbox>()
            .cancel_captured();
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
            vmux_input::PointerCaptureRef(
                fixture
                    .app
                    .world()
                    .get::<PointerCapture>(fixture.first)
                    .unwrap()
            )
            .owner(),
            None
        );
    }
}
