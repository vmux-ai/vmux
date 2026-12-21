use std::time::{Duration, Instant};

use bevy::prelude::*;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_layout::window::ToggleFullscreenRequest;
use vmux_window::macos_glass::{NativeWindowGlass, WindowGlassHandles};

use crate::platform::{DesktopPlatform, Host};

pub(crate) struct GlassPlugin;

impl Plugin for GlassPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<RevealActivationRetry>::default())
            .init_non_send::<WindowGlassHandles>()
            .add_message::<vmux_input::ExitFullscreenShortcut>()
            .add_systems(PreUpdate, install_window)
            .add_systems(
                Update,
                (
                    sync_window_visibility.in_set(vmux_ecs::WindowFullscreenSet),
                    keep_surface_background,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                toggle_fullscreen.in_set(vmux_command::ReadCommandRequests),
            )
            .add_systems(
                Last,
                (
                    reveal_window,
                    restore_fullscreen_after_reveal,
                    activate_revealed_window,
                )
                    .chain()
                    .in_set(crate::boot_status::WindowRevealSet)
                    .run_if(not(on_message::<AppExit>)),
            );
    }
}

#[derive(Component, Default)]
struct WindowGlassState {
    visible: bool,
    shadowed: bool,
    revealed: bool,
    revealed_at: Option<Instant>,
    active_confirmed: bool,
}

const ACTIVATION_RETRY_BUDGET: Duration = Duration::from_secs(3);

#[derive(bevy::ecs::system::SystemParam)]
struct GlassAppearance<'w, 's> {
    appearance: Single<'w, 's, &'static vmux_setting::ResolvedColorScheme>,
}

impl GlassAppearance<'_, '_> {
    fn fullscreen_background(&self) -> [f32; 3] {
        match self.appearance.0 {
            vmux_setting::ResolvedScheme::Light => {
                vmux_layout::window::WINDOW_BACKGROUND_LIGHT_SRGB
            }
            vmux_setting::ResolvedScheme::Dark => vmux_layout::window::WINDOW_BACKGROUND_DARK_SRGB,
        }
    }
}

fn install_window(
    mut handles: NonSendMut<WindowGlassHandles>,
    windows: Query<(Entity, &Window), (Without<WindowGlassState>, Without<vmux_ecs::TuiWindow>)>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (entity, window) in &windows {
        let Some(native) = NativeWindowGlass::install(entity) else {
            continue;
        };
        let state = if native.is_installed() {
            WindowGlassState {
                visible: true,
                shadowed: false,
                revealed: window.visible,
                revealed_at: window.visible.then_some(now),
                active_confirmed: window.visible,
            }
        } else {
            WindowGlassState {
                revealed: window.visible,
                ..default()
            }
        };
        handles.0.insert(entity, native);
        commands.entity(entity).insert(state);
    }
}

fn reveal_window(
    mut windows: Query<(&mut Window, &mut WindowGlassState)>,
    status: Single<&crate::boot_status::SplashStatus>,
    clock: Option<Res<Clock>>,
) {
    let background = Host::background_enabled();
    if !background && !status.reveal_ready {
        return;
    }
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (mut window, mut state) in &mut windows {
        if state.revealed {
            continue;
        }
        window.visible = true;
        state.revealed = true;
        state.revealed_at = Some(now);
    }
}

fn restore_fullscreen_after_reveal(
    handles: NonSend<WindowGlassHandles>,
    primary_window: Query<
        (
            Entity,
            &WindowGlassState,
            &crate::window::PendingFullscreenRestore,
        ),
        With<bevy::window::PrimaryWindow>,
    >,
    mut commands: Commands,
) {
    let Ok((window, state, pending)) = primary_window.single() else {
        return;
    };
    if !state.revealed {
        return;
    }
    if pending.0
        && let Some(native) = handles.0.get(&window)
        && !native.is_fullscreen()
    {
        native.toggle_fullscreen();
    }
    commands
        .entity(window)
        .remove::<crate::window::PendingFullscreenRestore>()
        .insert(crate::window::WindowRestoreComplete);
}

struct RevealActivationRetry;

fn activate_revealed_window(
    mut windows: Query<
        (Entity, &mut WindowGlassState),
        (With<Window>, Without<Deadline<RevealActivationRetry>>),
    >,
    clock: Option<Res<Clock>>,
    proxy: Option<Res<bevy::winit::EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (entity, mut state) in &mut windows {
        let should_attempt = state.revealed
            && !state.active_confirmed
            && state
                .revealed_at
                .is_none_or(|at| now.saturating_duration_since(at) < ACTIVATION_RETRY_BUDGET);
        if !should_attempt {
            continue;
        }
        if Host::focus_window(entity) {
            state.active_confirmed = true;
        } else if let Some(clock) = clock.as_deref() {
            commands
                .entity(entity)
                .insert(Deadline::<RevealActivationRetry>::after(
                    clock,
                    Duration::from_millis(50),
                ));
        } else if let Some(proxy) = proxy.as_ref() {
            let _ = proxy.send_event(bevy::winit::WinitUserEvent::WakeUp);
        }
    }
}

fn toggle_fullscreen(
    handles: NonSend<WindowGlassHandles>,
    focused_window: vmux_layout::window::FocusedWindow,
    mut reader: MessageReader<ToggleFullscreenRequest>,
) {
    let toggle = reader.read().count() > 0;
    if toggle
        && let Some(native) = focused_window
            .entity()
            .and_then(|window| handles.0.get(&window))
    {
        native.toggle_fullscreen();
    }
}

fn sync_window_visibility(
    mut handles: NonSendMut<WindowGlassHandles>,
    mut clear_color: ResMut<vmux_layout::window::WindowBackground>,
    appearance: GlassAppearance,
    mut window_q: Query<(
        Entity,
        &mut bevy::window::Window,
        &mut vmux_ecs::WindowFullscreen,
        &mut WindowGlassState,
    )>,
    focused_window: vmux_layout::window::FocusedWindow,
    mut exit_fullscreen: MessageReader<crate::window::ExitFullscreenRequest>,
    mut shortcut: MessageReader<vmux_input::ExitFullscreenShortcut>,
) {
    let mut focused_fullscreen = false;
    let exit_requested = exit_fullscreen.read().count() > 0;
    let shortcut_requested = shortcut.read().count() > 0;
    let exit_fullscreen = exit_requested || shortcut_requested;
    handles.0.retain(|entity, _| window_q.contains(*entity));
    for (entity, mut window, mut window_fullscreen, mut state) in &mut window_q {
        let Some(native) = handles.0.get(&entity) else {
            continue;
        };
        let bevy_fullscreen = matches!(
            window.mode,
            bevy::window::WindowMode::BorderlessFullscreen(_)
                | bevy::window::WindowMode::Fullscreen(..)
        );
        let native_fullscreen = native.is_fullscreen();
        let fullscreen = bevy_fullscreen || native_fullscreen;
        if focused_window.entity() == Some(entity) {
            focused_fullscreen = fullscreen;
            if exit_fullscreen {
                if native_fullscreen {
                    native.toggle_fullscreen();
                } else {
                    window.mode = bevy::window::WindowMode::Windowed;
                }
            }
        }
        if window_fullscreen.0 != fullscreen {
            window_fullscreen.0 = fullscreen;
        }

        let visible = !fullscreen;
        if native.has_backdrop() {
            native.sync_backdrop_frame();
            let shadowed = focused_window.entity() == Some(entity) && window.visible && !fullscreen;
            if state.shadowed != shadowed {
                native.set_backdrop_shadow(shadowed);
                state.shadowed = shadowed;
            }
        }
        if state.visible == visible {
            continue;
        }
        native.set_glass_visible(visible);
        state.visible = visible;
    }

    let [r, g, b] = appearance.fullscreen_background();
    let solid = focused_fullscreen || Host::background_enabled();
    let want_clear = if solid {
        Color::srgb(r, g, b)
    } else {
        Color::NONE
    };
    if clear_color.0 != want_clear {
        clear_color.0 = want_clear;
    }
}

fn keep_surface_background(
    windows: Query<
        (Entity, &vmux_ecs::WindowFullscreen),
        (With<Window>, Without<vmux_ecs::TuiWindow>),
    >,
    appearance: GlassAppearance,
) {
    let background = appearance.fullscreen_background();
    let background_mode = Host::background_enabled();
    let wallpaper = background_mode
        .then(|| std::env::var("VMUX_BACKGROUND_WALLPAPER").ok())
        .flatten()
        .filter(|path| !path.is_empty());
    for (entity, fullscreen) in &windows {
        NativeWindowGlass::apply_surface_background(
            entity,
            (fullscreen.0 || background_mode).then_some(background),
        );
        NativeWindowGlass::sync_surface_wallpaper(
            entity,
            (!fullscreen.0).then_some(wallpaper.as_deref()).flatten(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct GlassFixture;

    impl GlassFixture {
        fn reveal_test_app(reveal_ready: bool) -> App {
            let mut app = App::new();
            app.add_systems(Update, reveal_window);
            app.world_mut().spawn((
                Window {
                    visible: false,
                    ..default()
                },
                WindowGlassState::default(),
                bevy::window::PrimaryWindow,
            ));
            app.world_mut().spawn(crate::boot_status::SplashStatus {
                phase: crate::boot_status::BootPhase::Starting,
                reveal_ready,
            });
            app
        }
        fn activation_test_app(clock: Clock, state: WindowGlassState) -> (App, Entity) {
            let mut app = App::new();
            app.insert_resource(clock)
                .add_systems(Update, activate_revealed_window);
            let entity = app.world_mut().spawn((Window::default(), state)).id();
            (app, entity)
        }
    }

    #[test]
    fn startup_window_stays_hidden_until_reveal_ready() {
        let mut app = GlassFixture::reveal_test_app(false);

        app.update();

        let window = app
            .world_mut()
            .query_filtered::<&Window, With<bevy::window::PrimaryWindow>>()
            .single(app.world())
            .expect("primary window");
        assert!(!window.visible);
    }

    #[test]
    fn startup_window_reveals_after_reveal_ready() {
        let mut app = GlassFixture::reveal_test_app(true);

        app.update();

        let window = app
            .world_mut()
            .query_filtered::<&Window, With<bevy::window::PrimaryWindow>>()
            .single(app.world())
            .expect("primary window");
        assert!(window.visible);
    }

    #[test]
    fn no_activation_before_reveal() {
        let clock = Clock::fake(1_000);
        let (mut app, entity) =
            GlassFixture::activation_test_app(clock, WindowGlassState::default());
        app.update();
        assert!(
            !app.world()
                .entity(entity)
                .contains::<Deadline<RevealActivationRetry>>()
        );
    }

    #[test]
    fn activates_immediately_after_reveal() {
        let clock = Clock::fake(1_000);
        let now = vmux_ecs::time::ClockOps(&clock).now();
        for state in [
            WindowGlassState {
                revealed: true,
                ..default()
            },
            WindowGlassState {
                revealed: true,
                revealed_at: Some(now),
                ..default()
            },
        ] {
            let (mut app, entity) = GlassFixture::activation_test_app(clock.clone(), state);
            app.update();
            assert!(
                app.world()
                    .entity(entity)
                    .contains::<Deadline<RevealActivationRetry>>()
            );
        }
    }

    #[test]
    fn stops_once_confirmed() {
        let clock = Clock::fake(1_000);
        let now = vmux_ecs::time::ClockOps(&clock).now();
        let (mut app, entity) = GlassFixture::activation_test_app(
            clock,
            WindowGlassState {
                revealed: true,
                revealed_at: Some(now),
                active_confirmed: true,
                ..default()
            },
        );
        app.update();
        assert!(
            !app.world()
                .entity(entity)
                .contains::<Deadline<RevealActivationRetry>>()
        );
    }

    #[test]
    fn retries_within_budget_then_gives_up() {
        let clock = Clock::fake(10_000);
        let start = vmux_ecs::time::ClockOps(&clock).now();
        let (mut app, within) = GlassFixture::activation_test_app(
            clock.clone(),
            WindowGlassState {
                revealed: true,
                revealed_at: Some(start),
                ..default()
            },
        );
        vmux_ecs::time::ClockOps(&clock)
            .advance(ACTIVATION_RETRY_BUDGET - Duration::from_millis(50));
        app.update();
        assert!(
            app.world()
                .entity(within)
                .contains::<Deadline<RevealActivationRetry>>()
        );

        let clock = Clock::fake(10_000);
        let start = vmux_ecs::time::ClockOps(&clock).now();
        let (mut app, expired) = GlassFixture::activation_test_app(
            clock.clone(),
            WindowGlassState {
                revealed: true,
                revealed_at: Some(start),
                ..default()
            },
        );
        vmux_ecs::time::ClockOps(&clock)
            .advance(ACTIVATION_RETRY_BUDGET + Duration::from_millis(10));
        app.update();
        assert!(
            !app.world()
                .entity(expired)
                .contains::<Deadline<RevealActivationRetry>>()
        );
    }
}
