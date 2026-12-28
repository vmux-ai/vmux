use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::prelude::*;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_layout::window::ToggleFullscreenRequest;
use vmux_window::macos_glass::{
    MacosGlassPlugin, MacosGlassSet, ToggleNativeFullscreen, WindowBackdrop, WindowGlassInstalled,
    WindowGlassManaged, WindowSurface,
};

use crate::platform::{DesktopEnvConfig, WindowFocused};

pub(crate) struct GlassPlugin;

impl Plugin for GlassPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<RevealActivationRetry>::default(),
            MacosGlassPlugin,
        ))
        .add_message::<vmux_input::ExitFullscreenShortcut>()
        .configure_sets(
            Update,
            MacosGlassSet::SyncState.before(vmux_ecs::WindowFullscreenSet),
        )
        .configure_sets(
            Update,
            MacosGlassSet::Apply
                .after(vmux_ecs::WindowFullscreenSet)
                .after(vmux_ecs::CommandSet::ReadRequests),
        )
        .add_systems(PreUpdate, mark_managed.before(MacosGlassSet::Install))
        .add_systems(PreUpdate, init_window.after(MacosGlassSet::Install))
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
    revealed: bool,
    revealed_at: Option<Instant>,
    active_confirmed: bool,
}

const ACTIVATION_RETRY_BUDGET: Duration = Duration::from_secs(3);

fn mark_managed(
    windows: Query<
        Entity,
        (
            With<Window>,
            Without<WindowGlassManaged>,
            Without<vmux_contract::TuiWindow>,
        ),
    >,
    mut commands: Commands,
) {
    for entity in &windows {
        commands.entity(entity).insert(WindowGlassManaged);
    }
}

fn init_window(
    windows: Query<(Entity, &Window, &WindowGlassInstalled), Without<WindowGlassState>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (entity, window, installed) in &windows {
        let state = if installed.has_glass {
            WindowGlassState {
                revealed: window.visible,
                revealed_at: window.visible.then_some(now),
                active_confirmed: window.visible,
            }
        } else {
            WindowGlassState {
                revealed: window.visible,
                ..Default::default()
            }
        };
        commands.entity(entity).insert((
            state,
            WindowBackdrop {
                visible: installed.has_glass,
                shadowed: false,
            },
            WindowSurface::default(),
        ));
    }
}

fn reveal_window(
    mut windows: Query<(&mut Window, &mut WindowGlassState)>,
    status: Single<&crate::boot_status::SplashStatus>,
    clock: Option<Res<Clock>>,
) {
    let background = DesktopEnvConfig::from(()).background;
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
    primary_window: Query<
        (
            Entity,
            &WindowGlassState,
            Option<&WindowGlassInstalled>,
            &crate::window::PendingFullscreenRestore,
        ),
        With<bevy_window::PrimaryWindow>,
    >,
    mut commands: Commands,
) {
    let Ok((window, state, installed, pending)) = primary_window.single() else {
        return;
    };
    if !state.revealed {
        return;
    }
    if pending.0 && installed.is_some_and(|installed| !installed.native_fullscreen) {
        commands.trigger(ToggleNativeFullscreen(window));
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
    proxy: Option<Res<bevy_winit::EventLoopProxyWrapper>>,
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
        if WindowFocused::from(entity).0 {
            state.active_confirmed = true;
        } else if let Some(clock) = clock.as_deref() {
            commands
                .entity(entity)
                .insert(Deadline::<RevealActivationRetry>::after(
                    clock,
                    Duration::from_millis(50),
                ));
        } else if let Some(proxy) = proxy.as_ref() {
            let _ = proxy.send_event(bevy_winit::WinitUserEvent::WakeUp);
        }
    }
}

fn toggle_fullscreen(
    focused_window: vmux_layout::window::FocusedWindow,
    mut reader: MessageReader<ToggleFullscreenRequest>,
    mut commands: Commands,
) {
    if reader.read().count() > 0
        && let Some(window) = focused_window.entity()
    {
        commands.trigger(ToggleNativeFullscreen(window));
    }
}

fn sync_window_visibility(
    mut clear_colors: Query<&mut vmux_layout::window::WindowBackground>,
    appearance: Single<&vmux_setting::ResolvedColorScheme>,
    mut window_q: Query<(
        Entity,
        &mut bevy_window::Window,
        &mut vmux_ecs::WindowFullscreen,
        &WindowGlassInstalled,
        &mut WindowBackdrop,
    )>,
    focused_window: vmux_layout::window::FocusedWindow,
    mut exit_fullscreen: MessageReader<crate::window::ExitFullscreenRequest>,
    mut shortcut: MessageReader<vmux_input::ExitFullscreenShortcut>,
    mut commands: Commands,
) {
    let mut focused_fullscreen = false;
    let exit_requested = exit_fullscreen.read().count() > 0;
    let shortcut_requested = shortcut.read().count() > 0;
    let exit_fullscreen = exit_requested || shortcut_requested;
    for (entity, mut window, mut window_fullscreen, installed, mut backdrop) in &mut window_q {
        let bevy_fullscreen = matches!(
            window.mode,
            bevy_window::WindowMode::BorderlessFullscreen(_)
                | bevy_window::WindowMode::Fullscreen(..)
        );
        let native_fullscreen = installed.native_fullscreen;
        let fullscreen = bevy_fullscreen || native_fullscreen;
        if focused_window.entity() == Some(entity) {
            focused_fullscreen = fullscreen;
            if exit_fullscreen {
                if native_fullscreen {
                    commands.trigger(ToggleNativeFullscreen(entity));
                } else {
                    window.mode = bevy_window::WindowMode::Windowed;
                }
            }
        }
        if window_fullscreen.0 != fullscreen {
            window_fullscreen.0 = fullscreen;
        }
        let visible = !fullscreen;
        let shadowed = installed.has_backdrop
            && focused_window.entity() == Some(entity)
            && window.visible
            && !fullscreen;
        let desired = WindowBackdrop { visible, shadowed };
        if *backdrop != desired {
            *backdrop = desired;
        }
    }

    let [r, g, b] = match appearance.0 {
        vmux_setting::ResolvedScheme::Light => vmux_layout::window::WINDOW_BACKGROUND_LIGHT_SRGB,
        vmux_setting::ResolvedScheme::Dark => vmux_layout::window::WINDOW_BACKGROUND_DARK_SRGB,
    };
    let solid = focused_fullscreen || DesktopEnvConfig::from(()).background;
    let want_clear = if solid {
        [r, g, b, 1.0]
    } else {
        [0.0, 0.0, 0.0, 0.0]
    };
    if let Ok(mut clear_color) = clear_colors.single_mut()
        && clear_color.0 != want_clear
    {
        clear_color.0 = want_clear;
    }
}

fn keep_surface_background(
    mut windows: Query<
        (&vmux_ecs::WindowFullscreen, &mut WindowSurface),
        (With<Window>, Without<vmux_contract::TuiWindow>),
    >,
    appearance: Single<&vmux_setting::ResolvedColorScheme>,
    wallpapers: Query<&super::desktop::BackgroundWallpaper>,
) {
    let background = match appearance.0 {
        vmux_setting::ResolvedScheme::Light => vmux_layout::window::WINDOW_BACKGROUND_LIGHT_SRGB,
        vmux_setting::ResolvedScheme::Dark => vmux_layout::window::WINDOW_BACKGROUND_DARK_SRGB,
    };
    let background_mode = DesktopEnvConfig::from(()).background;
    let wallpaper = background_mode
        .then(|| wallpapers.iter().next().and_then(|res| res.0.clone()))
        .flatten();
    for (fullscreen, mut surface) in &mut windows {
        let desired = WindowSurface {
            opaque_srgb: (fullscreen.0 || background_mode).then_some(background),
            wallpaper: (!fullscreen.0).then(|| wallpaper.clone()).flatten(),
        };
        if *surface != desired {
            *surface = desired;
        }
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
                    ..Default::default()
                },
                WindowGlassState::default(),
                bevy_window::PrimaryWindow,
            ));
            app.world_mut()
                .spawn(crate::boot_status::SplashStatus { reveal_ready });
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
            .query_filtered::<&Window, With<bevy_window::PrimaryWindow>>()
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
            .query_filtered::<&Window, With<bevy_window::PrimaryWindow>>()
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
        let now = clock.now();
        for state in [
            WindowGlassState {
                revealed: true,
                ..Default::default()
            },
            WindowGlassState {
                revealed: true,
                revealed_at: Some(now),
                ..Default::default()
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
        let now = clock.now();
        let (mut app, entity) = GlassFixture::activation_test_app(
            clock,
            WindowGlassState {
                revealed: true,
                revealed_at: Some(now),
                active_confirmed: true,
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
        let start = clock.now();
        let (mut app, within) = GlassFixture::activation_test_app(
            clock.clone(),
            WindowGlassState {
                revealed: true,
                revealed_at: Some(start),
                ..Default::default()
            },
        );
        clock.advance(ACTIVATION_RETRY_BUDGET - Duration::from_millis(50));
        app.update();
        assert!(
            app.world()
                .entity(within)
                .contains::<Deadline<RevealActivationRetry>>()
        );

        let clock = Clock::fake(10_000);
        let start = clock.now();
        let (mut app, expired) = GlassFixture::activation_test_app(
            clock.clone(),
            WindowGlassState {
                revealed: true,
                revealed_at: Some(start),
                ..Default::default()
            },
        );
        clock.advance(ACTIVATION_RETRY_BUDGET + Duration::from_millis(10));
        app.update();
        assert!(
            !app.world()
                .entity(expired)
                .contains::<Deadline<RevealActivationRetry>>()
        );
    }
}
