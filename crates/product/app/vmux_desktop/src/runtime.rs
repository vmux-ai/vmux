use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
#[cfg(feature = "tray")]
use bevy_state::app::StatesPlugin;
use bevy_state::prelude::*;
use bevy_window::{Monitor, Window};
use bevy_winit::{EventLoopProxyWrapper, WinitSettings, WinitUserEvent};
use std::time::{Duration, Instant};
#[cfg(feature = "tray")]
use vmux_api::protocol::ProcessId;
use vmux_cef::core::prelude::{
    Browsers, MessageLoopWake, set_all_osr_hidden,
    windowless_frame_interval_from_refresh_millihertz,
};
use vmux_cef::prelude::WebviewSet;
#[cfg(feature = "tray")]
use vmux_contract::terminal::{PtyExited, Terminal};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
#[cfg(feature = "tray")]
use vmux_ecs::{OperationBundle, OperationState};
#[cfg(feature = "tray")]
use vmux_window::dialog::{
    DialogButtons, DialogLevel, MessageDialogOutcome, MessageDialogSpec, NativeDialogPlugin,
    NativeDialogSet,
};
#[cfg(feature = "tray")]
use vmux_window::menu::MenuSet;
pub use vmux_window::{HideAllWindowsRequest, ShowAllWindowsRequest};
use vmux_window::{ReactiveWakeMode, ReactiveWakePolicy, ReactiveWakeRequest};

use crate::platform::{MIN_FOREGROUND_CEF_WAKE_INTERVAL, RuntimePlatformPlugin, WindowFocused};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ShowAllWindowsSet;

pub struct RuntimePlugin;

impl Plugin for RuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            RuntimePlatformPlugin,
            DeadlinePlugin::<RevealWakeTick>::default(),
            vmux_window::ShutdownSignalPlugin,
        ))
        .add_systems(Startup, spawn_reveal_wake_owner)
        .add_message::<HideAllWindowsRequest>()
        .add_message::<ShowAllWindowsRequest>()
        .add_message::<vmux_input::HideWindowsShortcut>()
        .add_systems(
            Update,
            hide_all_windows
                .after(vmux_ecs::CommandSet::ReadRequests)
                .after(crate::window::CloseWindowSet),
        )
        .add_systems(
            Update,
            show_all_windows
                .in_set(ShowAllWindowsSet)
                .after(hide_all_windows),
        )
        .add_systems(
            Update,
            keep_awake_while_revealing.run_if(not(on_message::<AppExit>)),
        )
        .configure_sets(
            Last,
            vmux_store::AutoSaveSet::Flush.before(WebviewSet::Shutdown),
        );
        #[cfg(feature = "tray")]
        app.init_state::<QuitConfirmationPhase>()
            .add_plugins(NativeDialogPlugin)
            .add_message::<QuitRequest>()
            .add_systems(
                Update,
                request_quit
                    .run_if(in_state(QuitConfirmationPhase::Idle))
                    .after(show_all_windows)
                    .after(MenuSet::Dispatch),
            )
            .add_systems(Update, start_quit_confirmation.after(request_quit))
            .add_systems(
                Update,
                resolve_quit_confirmation
                    .run_if(in_state(QuitConfirmationPhase::Confirming))
                    .after(start_quit_confirmation)
                    .after(NativeDialogSet::Collect),
            )
            .add_systems(
                Update,
                sync_winit_power_mode
                    .after(request_quit)
                    .run_if(not(on_message::<AppExit>)),
            );
        #[cfg(not(feature = "tray"))]
        app.add_systems(
            Update,
            sync_winit_power_mode
                .after(show_all_windows)
                .run_if(not(on_message::<AppExit>)),
        );
        let world = app.world_mut();
        if world.query::<&WakePolicy>().iter(world).next().is_none() {
            world.spawn((Name::new("Desktop wake policy"), WakePolicy::default()));
        }
    }

    #[cfg(feature = "tray")]
    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<StatesPlugin>(),
            "RuntimePlugin requires StatesPlugin"
        );
    }
}

#[cfg(feature = "tray")]
#[vmux_feature::command::command(decode, "tray_quit")]
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuitRequest;

#[cfg(feature = "tray")]
#[derive(States, Default, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum QuitConfirmationPhase {
    #[default]
    Idle,
    Confirming,
}

#[cfg(feature = "tray")]
#[derive(Component)]
struct QuitConfirmation {
    count: usize,
}

#[cfg(feature = "tray")]
fn start_quit_confirmation(
    confirmations: Query<(Entity, &QuitConfirmation), Added<QuitConfirmation>>,
    mut commands: Commands,
) {
    for (entity, confirmation) in &confirmations {
        let description = if confirmation.count == 1 {
            "A terminal is still running. Quit anyway?".to_string()
        } else {
            format!(
                "{} terminals are still running. Quit anyway?",
                confirmation.count
            )
        };
        commands.entity(entity).insert((
            OperationBundle::named("desktop.quit_confirmation"),
            MessageDialogSpec::new("Quit Vmux?", description)
                .level(DialogLevel::Warning)
                .buttons(DialogButtons::OkCancel),
        ));
    }
}

#[derive(Component, Clone, Copy, Debug)]
pub struct WakePolicy {
    reactive: ReactiveWakePolicy,
    background_cef_wake_interval: Duration,
    min_foreground_cef_wake_interval: Duration,
}

impl Default for WakePolicy {
    fn default() -> Self {
        Self {
            reactive: ReactiveWakePolicy::DEFAULT,
            background_cef_wake_interval: Duration::from_secs(1),
            min_foreground_cef_wake_interval: MIN_FOREGROUND_CEF_WAKE_INTERVAL,
        }
    }
}

#[derive(Clone, Copy)]
struct WakeEvaluation {
    reactive: ReactiveWakePolicy,
    background_cef_wake_interval: Duration,
    min_foreground_cef_wake_interval: Duration,
}

impl From<WakePolicy> for WakeEvaluation {
    fn from(policy: WakePolicy) -> Self {
        Self {
            reactive: policy.reactive,
            background_cef_wake_interval: policy.background_cef_wake_interval,
            min_foreground_cef_wake_interval: policy.min_foreground_cef_wake_interval,
        }
    }
}

impl WakeEvaluation {
    fn foreground_settings(
        &self,
        live_resize: bool,
        pointer_inside_windowed_page: bool,
    ) -> WinitSettings {
        WinitSettings::from(ReactiveWakeRequest {
            policy: self.reactive,
            mode: ReactiveWakeMode::Foreground {
                live_resize,
                pointer_inside_windowed_page,
            },
        })
    }

    fn hidden(&self) -> WinitSettings {
        WinitSettings::from(ReactiveWakeRequest {
            policy: self.reactive,
            mode: ReactiveWakeMode::Hidden,
        })
    }

    fn foreground_cef(&self, refresh_rates: impl IntoIterator<Item = Option<u32>>) -> Duration {
        let display = windowless_frame_interval_from_refresh_millihertz(
            refresh_rates.into_iter().flatten().max(),
        );
        display.max(self.min_foreground_cef_wake_interval)
    }

    fn cef(
        &self,
        all_hidden: bool,
        any_visible: bool,
        any_focused: bool,
        foreground_interval: Duration,
    ) -> Duration {
        if all_hidden || !any_visible || !any_focused {
            self.background_cef_wake_interval
        } else {
            foreground_interval
        }
    }
}

fn sync_winit_power_mode(
    policies: Query<&WakePolicy>,
    mut settings: ResMut<WinitSettings>,
    wake_policy: Option<Res<MessageLoopWake>>,
    windows: Query<&Window>,
    monitors: Query<&Monitor>,
    pointers: Query<(
        &Window,
        Option<&vmux_input::WindowGesture>,
        Option<&vmux_browser::WindowPointerRegions>,
    )>,
) {
    let Ok(policy) = policies.single() else {
        return;
    };
    let policy = WakeEvaluation::from(*policy);
    let all_hidden = windows.iter().all(|w| !w.visible);
    let any_visible = windows.iter().any(|w| w.visible);
    let any_focused = windows.iter().any(|w| w.visible && w.focused);
    let live_resize = pointers.iter().any(|(window, gesture, _)| {
        window.visible && gesture.is_some_and(|gesture| gesture.live_resize)
    });
    let pointer_inside_windowed_page = pointers.iter().any(|(window, _, regions)| {
        window.focused && regions.is_some_and(|regions| regions.layout || regions.windowed)
    });
    let next = if all_hidden {
        policy.hidden()
    } else {
        policy.foreground_settings(live_resize, pointer_inside_windowed_page)
    };
    if settings.focused_mode != next.focused_mode || settings.unfocused_mode != next.unfocused_mode
    {
        *settings = next;
    }
    if let Some(cef_policy) = wake_policy {
        cef_policy.set_min_wake_interval(policy.cef(
            all_hidden,
            any_visible,
            any_focused,
            policy.foreground_cef(monitors.iter().map(|m| m.refresh_rate_millihertz)),
        ));
    }
}

struct RevealWakeTick;

#[derive(Component, Default)]
struct RevealWakeOwner {
    started_at: Option<Instant>,
}

fn spawn_reveal_wake_owner(mut commands: Commands) {
    commands.spawn((Name::new("Reveal wake owner"), RevealWakeOwner::default()));
}

fn keep_awake_while_revealing(
    mut owners: Query<(
        Entity,
        &mut RevealWakeOwner,
        Option<&Deadline<RevealWakeTick>>,
    )>,
    clock: Option<Res<Clock>>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    wake_policy: Option<Res<MessageLoopWake>>,
    pending: Query<(), With<vmux_layout::PendingWebviewReveal>>,
    mut commands: Commands,
) {
    if pending.is_empty() {
        for (entity, mut owner, deadline) in &mut owners {
            owner.started_at = None;
            if deadline.is_some() {
                commands.entity(entity).remove::<Deadline<RevealWakeTick>>();
            }
        }
        return;
    }
    if let Some(wake_policy) = wake_policy {
        wake_policy.begin_interaction();
    }
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (entity, mut owner, deadline) in &mut owners {
        let started = *owner.started_at.get_or_insert(now);
        if now.saturating_duration_since(started) >= Duration::from_secs(10) {
            if deadline.is_some() {
                commands.entity(entity).remove::<Deadline<RevealWakeTick>>();
            }
            continue;
        }
        if deadline.is_some() {
            continue;
        }
        if let Some(clock) = clock.as_deref() {
            commands
                .entity(entity)
                .insert(Deadline::<RevealWakeTick>::after(
                    clock,
                    Duration::from_millis(16),
                ));
        } else if let Some(proxy) = &proxy {
            let _ = (**proxy).send_event(WinitUserEvent::WakeUp);
        }
    }
}

fn hide_all_windows(
    mut requests: MessageReader<HideAllWindowsRequest>,
    mut shortcuts: MessageReader<vmux_input::HideWindowsShortcut>,
    mut windows: Query<&mut Window>,
    browsers: Option<NonSend<Browsers>>,
) {
    if requests.read().count() == 0 && shortcuts.read().count() == 0 {
        return;
    }
    for mut window in &mut windows {
        window.visible = false;
    }
    if let Some(browsers) = browsers {
        set_all_osr_hidden(&browsers);
    }
}

fn show_all_windows(
    mut requests: MessageReader<ShowAllWindowsRequest>,
    mut windows: Query<(Entity, &mut Window)>,
) {
    if requests.read().count() == 0 {
        return;
    }
    for (entity, mut window) in &mut windows {
        window.visible = true;
        let _ = WindowFocused::from(entity).0;
    }
}

#[cfg(feature = "tray")]
fn request_quit(
    mut requests: MessageReader<QuitRequest>,
    terminals: Query<(), (With<Terminal>, With<ProcessId>, Without<PtyExited>)>,
    confirmation: Query<(), With<QuitConfirmation>>,
    mut next_phase: ResMut<NextState<QuitConfirmationPhase>>,
    mut exits: MessageWriter<AppExit>,
    mut commands: Commands,
) {
    if requests.read().count() == 0 || !confirmation.is_empty() {
        return;
    }
    let live = terminals.iter().count();
    if live > 0 {
        commands.spawn((
            QuitConfirmation { count: live },
            DespawnOnExit(QuitConfirmationPhase::Confirming),
        ));
        next_phase.set(QuitConfirmationPhase::Confirming);
        return;
    }
    exits.write(AppExit::Success);
}

#[cfg(feature = "tray")]
fn resolve_quit_confirmation(
    confirmations: Query<(Option<&MessageDialogOutcome>, &OperationState), With<QuitConfirmation>>,
    mut next_phase: ResMut<NextState<QuitConfirmationPhase>>,
    mut exits: MessageWriter<AppExit>,
) {
    for (result, state) in &confirmations {
        if let Some(result) = result {
            next_phase.set(QuitConfirmationPhase::Idle);
            if result.0 {
                exits.write(AppExit::Success);
            }
            continue;
        }
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            next_phase.set(QuitConfirmationPhase::Idle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    use bevy_ecs::schedule::{NodeId, ScheduleLabel, Schedules};
    use bevy_winit::UpdateMode;
    use std::fs;
    use std::path::Path;
    #[cfg(feature = "tray")]
    use vmux_ecs::page::PrewarmedPage;

    #[cfg(feature = "tray")]
    #[test]
    fn prewarmed_terminal_pages_do_not_trigger_quit_confirmation() {
        let mut app = App::new();
        app.add_plugins(StatesPlugin)
            .init_state::<QuitConfirmationPhase>()
            .add_message::<QuitRequest>()
            .add_message::<AppExit>()
            .add_systems(
                Update,
                request_quit.run_if(in_state(QuitConfirmationPhase::Idle)),
            );
        for _ in 0..2 {
            app.world_mut().spawn((Terminal, PrewarmedPage));
        }
        app.world_mut()
            .resource_mut::<Messages<QuitRequest>>()
            .write(QuitRequest);

        app.update();

        let exits: Vec<AppExit> = app
            .world_mut()
            .resource_mut::<Messages<AppExit>>()
            .drain()
            .collect();
        assert_eq!(exits, vec![AppExit::Success]);
        let world = app.world_mut();
        if world.query::<&WakePolicy>().iter(world).next().is_none() {
            world.spawn((Name::new("Desktop wake policy"), WakePolicy::default()));
        }
    }

    #[cfg(feature = "tray")]
    #[test]
    fn a_live_terminal_process_still_requires_quit_confirmation() {
        let mut app = App::new();
        app.add_plugins(StatesPlugin)
            .init_state::<QuitConfirmationPhase>()
            .add_message::<QuitRequest>()
            .add_message::<AppExit>()
            .add_systems(
                Update,
                (
                    request_quit.run_if(in_state(QuitConfirmationPhase::Idle)),
                    resolve_quit_confirmation.run_if(in_state(QuitConfirmationPhase::Confirming)),
                )
                    .chain(),
            );
        app.world_mut().spawn((Terminal, ProcessId::default()));
        app.world_mut().write_message(QuitRequest);
        app.update();
        assert!(app.world().resource::<Messages<AppExit>>().is_empty());
        let (entity, confirmation) = app
            .world_mut()
            .query::<(Entity, &QuitConfirmation)>()
            .single(app.world())
            .unwrap();
        assert_eq!(confirmation.count, 1);

        app.world_mut()
            .entity_mut(entity)
            .insert((OperationState::Running, MessageDialogOutcome(false)));
        app.update();
        app.update();
        assert_eq!(
            *app.world().resource::<State<QuitConfirmationPhase>>().get(),
            QuitConfirmationPhase::Idle
        );
        assert!(
            app.world_mut()
                .query::<&QuitConfirmation>()
                .iter(app.world())
                .next()
                .is_none()
        );
    }

    #[test]
    fn no_continuous_update_mode_anywhere_in_workspace() {
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(4)
            .expect("workspace root");
        let banned = ["UpdateMode", "::", "Continuous"].concat();
        let mut offenders = Vec::new();
        for root in ["crates", "patches"] {
            let dir = workspace_root.join(root);
            if !dir.exists() {
                continue;
            }
            walk_rs_files(&dir, &mut |path, source| {
                if path.ends_with("runtime.rs") {
                    return;
                }
                for (lineno, line) in source.lines().enumerate() {
                    let stripped = line.trim_start();
                    if stripped.starts_with("//") || stripped.starts_with("///") {
                        continue;
                    }
                    if line.contains(&banned) {
                        offenders.push(format!(
                            "{}:{}: {}",
                            path.display(),
                            lineno + 1,
                            line.trim()
                        ));
                    }
                }
            });
        }
        assert!(
            offenders.is_empty(),
            "Bevy `UpdateMode::Continuous` is banned in vmux (causes 100-200% idle CPU). Use `UpdateMode::Reactive` and route missing wake sources via `EventLoopProxy::send_event(WinitUserEvent::WakeUp)`. See AGENTS.md. Offenders:\n{}",
            offenders.join("\n")
        );
    }

    fn walk_rs_files(dir: &Path, visit: &mut dyn FnMut(&Path, &str)) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().and_then(|n| n.to_str()) == Some("target") {
                    continue;
                }
                walk_rs_files(&path, visit);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs")
                && let Ok(source) = fs::read_to_string(&path)
            {
                visit(&path, &source);
            }
        }
    }

    #[test]
    fn foreground_power_mode_is_reactive_when_focused() {
        let control = WakeEvaluation::from(WakePolicy::default());
        let settings = control.foreground_settings(false, false);

        let UpdateMode::Reactive {
            wait,
            react_to_device_events,
            react_to_user_events,
            react_to_window_events,
        } = settings.focused_mode
        else {
            panic!(
                "focused mode must be Reactive, got {:?}",
                settings.focused_mode
            );
        };
        assert_eq!(wait, Duration::from_secs(1));
        assert!(react_to_user_events);
        assert_eq!(
            settings.unfocused_mode,
            UpdateMode::reactive_low_power(Duration::from_secs(1))
        );
        assert!(!react_to_device_events);
        assert!(react_to_window_events);

        let UpdateMode::Reactive {
            wait: resize_wait,
            react_to_window_events: resize_window,
            ..
        } = control.foreground_settings(true, false).focused_mode
        else {
            panic!("focused mode must be Reactive");
        };
        assert_eq!(resize_wait, Duration::from_millis(16));
        assert!(!resize_window);

        let layout_hover = control.foreground_settings(false, true);
        let UpdateMode::Reactive {
            react_to_window_events: layout_window,
            ..
        } = layout_hover.focused_mode
        else {
            panic!("focused mode must be Reactive");
        };
        assert!(!layout_window);
    }

    #[cfg(target_os = "macos")]
    fn platform_systems(label: impl ScheduleLabel) -> Vec<String> {
        let mut app = App::new();
        app.add_plugins(RuntimePlatformPlugin);
        let mut schedules = app.world_mut().remove_resource::<Schedules>().unwrap();
        let Some(mut schedule) = schedules.remove(label) else {
            return Vec::new();
        };
        schedule.initialize(app.world_mut()).unwrap();
        let graph = schedule.graph();

        let mut names = Vec::new();
        for (parent, child) in graph.hierarchy().graph().all_edges() {
            let (NodeId::Set(set), NodeId::System(_)) = (parent, child) else {
                continue;
            };
            let Some(set) = graph.system_sets.get(set) else {
                continue;
            };
            let rendered = format!("{set:?}");
            if let Some(path) = rendered.strip_prefix("SystemTypeSet:")
                && let Some(name) = path.rsplit("::").next()
            {
                names.push(name.to_string());
            }
        }
        names
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn startup_installs_the_input_wake_monitor_and_activates_the_window() {
        let startup = platform_systems(Startup);
        assert!(
            startup.contains(&"install_input_wake_monitor".to_string()),
            "startup systems: {startup:?}"
        );
        assert!(
            startup.contains(&"activate_primary_window".to_string()),
            "startup systems: {startup:?}"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn app_activation_starts_during_boot() {
        let update = platform_systems(Update);
        assert!(
            update.contains(&"activate".to_string()),
            "update systems: {update:?}"
        );
    }

    #[test]
    fn hidden_power_mode_ignores_stale_window_focus() {
        let settings = WakeEvaluation::from(WakePolicy::default()).hidden();

        assert_eq!(
            settings.focused_mode,
            UpdateMode::reactive_low_power(Duration::from_secs(60))
        );
        assert_eq!(
            settings.unfocused_mode,
            UpdateMode::reactive_low_power(Duration::from_secs(60))
        );
    }

    #[test]
    fn cef_wake_policy_uses_the_platform_foreground_cap() {
        let control = WakeEvaluation::from(WakePolicy::default());
        assert_eq!(
            control.foreground_cef([Some(60_000)]),
            MIN_FOREGROUND_CEF_WAKE_INTERVAL
        );
        assert_eq!(
            control.foreground_cef([Some(144_000)]),
            MIN_FOREGROUND_CEF_WAKE_INTERVAL,
            "a faster panel must not make the app wake faster"
        );
        #[cfg(target_os = "macos")]
        assert_eq!(
            control.foreground_cef([Some(20_000)]),
            MIN_FOREGROUND_CEF_WAKE_INTERVAL
        );
        #[cfg(not(target_os = "macos"))]
        assert_eq!(
            control.foreground_cef([Some(20_000)]),
            Duration::from_millis(50)
        );
        assert!(control.foreground_cef([Some(2_000)]) > MIN_FOREGROUND_CEF_WAKE_INTERVAL);
        assert_eq!(
            control.cef(false, true, true, Duration::from_millis(7)),
            Duration::from_millis(7)
        );
    }

    #[test]
    fn cef_wake_policy_throttles_visible_unfocused() {
        assert_eq!(
            WakeEvaluation::from(WakePolicy::default()).cef(
                false,
                true,
                false,
                Duration::from_millis(7)
            ),
            Duration::from_secs(1)
        );
    }

    #[test]
    fn cef_wake_policy_throttles_hidden() {
        let control = WakeEvaluation::from(WakePolicy::default());
        assert_eq!(
            control.cef(false, false, true, Duration::from_millis(7)),
            Duration::from_secs(1)
        );
        assert_eq!(
            control.cef(true, true, true, Duration::from_millis(7)),
            Duration::from_secs(1)
        );
    }
}
