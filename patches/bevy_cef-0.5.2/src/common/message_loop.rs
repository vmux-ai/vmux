#[cfg(target_os = "macos")]
use crate::CefOsCryptKeyProvider;
use crate::RunOnMainThread;
use crate::common::WebviewSource;
#[cfg(target_os = "macos")]
use crate::common::os_crypt::OsCryptConfigurator;
use crate::core::prelude::*;
use bevy::prelude::*;
use cef::args::Args;
use cef::{Settings, api_hash, execute_process, initialize, shutdown, sys};

/// Controls the CEF message loop.
///
/// Uses `external_message_pump` on all platforms.
pub struct MessageLoopPlugin {
    pub config: CommandLineConfig,
    pub extensions: CefExtensions,
    pub root_cache_path: Option<String>,
    pub locale: String,
    pub accept_language_list: String,
    #[cfg(target_os = "macos")]
    pub os_crypt_key_provider: Option<CefOsCryptKeyProvider>,
}

#[derive(Resource, Default)]
pub struct CefShutdownState {
    started: bool,
}

impl CefShutdownState {
    pub fn started(&self) -> bool {
        self.started
    }
}

impl Plugin for MessageLoopPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(not(target_os = "macos"))]
        let render_process_binary = render_process_path();

        #[cfg(target_os = "macos")]
        load_cef_library(app);

        #[cfg(target_os = "macos")]
        if let Some(provider) = self.os_crypt_key_provider {
            OsCryptConfigurator::configure(provider)
                .unwrap_or_else(|error| panic!("failed to configure browser storage: {error}"));
        }

        let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
        let args = Args::new();
        let (tx, rx) = std::sync::mpsc::channel();

        // macOS pumps CEF from a native CFRunLoop timer (see below), so the pump must NOT wake
        // Bevy — leave the wake proxy unset there.
        #[cfg(target_os = "macos")]
        let wake_proxy: Option<WakeProxy> = None;
        #[cfg(not(target_os = "macos"))]
        let wake_proxy = app
            .world()
            .get_resource::<bevy::winit::EventLoopProxyWrapper>()
            .map(|wrapper| (**wrapper).clone());
        let wake_policy = MessageLoopWakePolicy::default();

        let mut cef_app = BrowserProcessAppBuilder::build(
            tx,
            self.config.clone(),
            self.extensions.clone(),
            wake_proxy,
            wake_policy.clone(),
        );

        // On macOS and when a separate render process binary is available,
        // execute_process is called here. For the browser process it returns -1
        // and falls through; subprocesses exit immediately.
        #[cfg(target_os = "macos")]
        {
            let ret = execute_process(
                Some(args.as_main_args()),
                Some(&mut cef_app),
                std::ptr::null_mut(),
            );
            if ret >= 0 {
                std::process::exit(ret);
            }
        }

        #[cfg(not(target_os = "macos"))]
        cef_initialize_other(
            &args,
            &mut cef_app,
            self.root_cache_path.as_deref(),
            &self.locale,
            &self.accept_language_list,
            render_process_binary.as_deref(),
        );
        #[cfg(target_os = "macos")]
        cef_initialize_macos(
            &args,
            &mut cef_app,
            self.root_cache_path.as_deref(),
            &self.locale,
            &self.accept_language_list,
        );

        app.insert_resource(wake_policy.clone())
            .init_resource::<CefShutdownState>()
            .insert_non_send(cef_app)
            .insert_non_send(RunOnMainThread)
            .add_systems(
                Last,
                close_all_browsers_then_cef_shutdown
                    .in_set(crate::webview::CefSystems::Shutdown)
                    .after(bevy::window::ExitSystems)
                    .run_if(on_message::<AppExit>),
            );

        // non-macOS: pump CEF once per Bevy tick (the wake-throttle thread wakes the loop).
        #[cfg(not(target_os = "macos"))]
        app.insert_non_send(MessageLoopWorkingReceiver(rx))
            .add_systems(Main, cef_do_message_loop_work.before(Main::run_main));

        #[cfg(target_os = "macos")]
        {
            app.insert_non_send(cef_pump_timer::install(rx, wake_policy, 1.0 / 60.0));
        }
    }
}

#[cfg(target_os = "macos")]
pub(super) fn cef_framework_binary_path() -> std::path::PathBuf {
    #[cfg(feature = "debug")]
    {
        return debug_chromium_embedded_framework_dir_path().join("Chromium Embedded Framework");
    }
    #[cfg(not(feature = "debug"))]
    {
        std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("Frameworks")
            .join("Chromium Embedded Framework.framework")
            .join("Chromium Embedded Framework")
    }
}

#[cfg(target_os = "macos")]
fn load_cef_library(app: &mut App) {
    macos::install_cef_app_protocol();
    #[cfg(all(target_os = "macos", feature = "debug"))]
    let loader = DebugLibraryLoader::new();
    #[cfg(all(target_os = "macos", not(feature = "debug")))]
    let loader = cef::library_loader::LibraryLoader::new(&std::env::current_exe().unwrap(), false);
    assert!(loader.load());
    app.insert_non_send(loader);
}

#[cfg(all(target_os = "macos", feature = "debug"))]
struct MainBundle<'a>(&'a std::path::Path);

#[cfg(all(target_os = "macos", feature = "debug"))]
impl MainBundle<'_> {
    fn path(&self) -> String {
        for path in self.0.ancestors() {
            if path.extension().is_some_and(|extension| extension == "app") {
                return path.to_string_lossy().into_owned();
            }
        }
        String::new()
    }
}

#[cfg(target_os = "macos")]
fn cef_initialize_macos(
    args: &Args,
    cef_app: &mut cef::App,
    root_cache_path: Option<&str>,
    locale: &str,
    accept_language_list: &str,
) {
    // Ensure the cache directory exists before CEF tries to use it.
    // Empty/whitespace paths are valid (CEF treats them as "use default"), so skip those.
    if let Some(path) = root_cache_path.filter(|p| !p.trim().is_empty()) {
        std::fs::create_dir_all(path)
            .unwrap_or_else(|e| panic!("failed to create root_cache_path directory '{path}': {e}"));
    }

    let browser_subprocess_path = {
        #[cfg(feature = "debug")]
        {
            let subprocess = debug_render_process_path();
            assert!(
                subprocess.is_file(),
                "CEF macOS debug render process missing at {}.\n\
The helper must live under the framework Libraries/ folder (not only in target/debug/): Chromium loads libGLESv2 and related dylibs relative to the subprocess path; a helper next to your app breaks GPU/subprocess startup and often yields ERR_UNKNOWN_URL_SCHEME for vmux://.\n\
Fix: make install-debug-render-process  (or: cargo build -p bevy_cef_debug_render_process && cp target/debug/bevy_cef_debug_render_process '{}')",
                subprocess.display(),
                debug_render_process_path().display(),
            );
            subprocess
                .to_str()
                .expect("debug render subprocess path must be UTF-8")
                .to_string()
        }
        #[cfg(not(feature = "debug"))]
        {
            let exe = std::env::current_exe().unwrap();
            let app_name = exe.file_name().unwrap().to_str().unwrap();
            let helper = exe
                .parent()
                .unwrap() // MacOS/
                .parent()
                .unwrap() // Contents/
                .join("Frameworks")
                .join(format!("{app_name} Helper.app"))
                .join("Contents")
                .join("MacOS")
                .join(format!("{app_name} Helper"));
            helper
                .to_str()
                .expect("helper subprocess path must be UTF-8")
                .to_string()
        }
    };

    let settings = Settings {
        #[cfg(feature = "debug")]
        framework_dir_path: debug_chromium_embedded_framework_dir_path()
            .to_str()
            .unwrap()
            .into(),
        #[cfg(feature = "debug")]
        main_bundle_path: MainBundle(&std::env::current_exe().unwrap())
            .path()
            .as_str()
            .into(),
        browser_subprocess_path: browser_subprocess_path.as_str().into(),
        no_sandbox: true as _,
        root_cache_path: root_cache_path.unwrap_or_default().into(),
        locale: locale.into(),
        accept_language_list: accept_language_list.into(),
        background_color: 0x00000000,
        windowless_rendering_enabled: true as _,
        external_message_pump: true as _,
        disable_signal_handlers: true as _,
        log_severity: cef::LogSeverity::DISABLE,
        ..Default::default()
    };
    assert_eq!(
        initialize(
            Some(args.as_main_args()),
            Some(&settings),
            Some(cef_app),
            std::ptr::null_mut(),
        ),
        1,
        "cef_initialize failed: root_cache_path={root_cache_path:?}",
    );
}

#[cfg(not(target_os = "macos"))]
fn cef_initialize_other(
    args: &Args,
    cef_app: &mut cef::App,
    root_cache_path: Option<&str>,
    locale: &str,
    accept_language_list: &str,
    render_process_binary: Option<&std::path::Path>,
) {
    // Ensure the cache directory exists before CEF tries to use it.
    // Empty/whitespace paths are valid (CEF treats them as "use default"), so skip those.
    if let Some(path) = root_cache_path.filter(|p| !p.trim().is_empty()) {
        std::fs::create_dir_all(path)
            .unwrap_or_else(|e| panic!("failed to create root_cache_path directory '{path}': {e}"));
    }

    let subprocess_path: String = render_process_binary
        .and_then(|p| p.to_str())
        .unwrap_or_default()
        .into();

    let settings = Settings {
        browser_subprocess_path: subprocess_path.as_str().into(),
        no_sandbox: true as _,
        root_cache_path: root_cache_path.unwrap_or_default().into(),
        locale: locale.into(),
        accept_language_list: accept_language_list.into(),
        background_color: 0x00000000,
        windowless_rendering_enabled: true as _,
        external_message_pump: true as _,
        disable_signal_handlers: false as _,
        log_severity: cef::LogSeverity::DISABLE,
        ..Default::default()
    };
    assert_eq!(
        initialize(
            Some(args.as_main_args()),
            Some(&settings),
            Some(cef_app),
            std::ptr::null_mut(),
        ),
        1,
        "cef_initialize failed: root_cache_path={root_cache_path:?}, subprocess={subprocess_path:?}",
    );
}

// macOS pumps CEF from a CFRunLoop timer (see `cef_pump_timer`), so this Bevy-tick pump is only
// registered on other platforms.
#[cfg(not(target_os = "macos"))]
fn cef_do_message_loop_work(
    receiver: NonSend<MessageLoopWorkingReceiver>,
    mut timer: Local<Option<MessageLoopTimer>>,
    mut max_delay_timer: Local<MessageLoopWorkingMaxDelayTimer>,
) {
    while let Ok(t) = receiver.try_recv() {
        timer.replace(t);
    }
    if timer.as_ref().map(|t| t.is_finished()).unwrap_or(false) || max_delay_timer.is_finished() {
        *max_delay_timer = MessageLoopWorkingMaxDelayTimer::default();
        timer.take();
    }
    // Pump once per Bevy tick. Input handlers still do immediate targeted pumps after key events.
    cef::do_message_loop_work();
}

/// Close every open CEF browser before [`shutdown`]. Calling `cef::shutdown` while browsers still
/// exist can crash the process (e.g. quitting from the command bar or ⌘Q).
fn close_all_browsers_then_cef_shutdown(
    mut browsers: NonSendMut<Browsers>,
    mut exits: MessageReader<AppExit>,
    webviews: Query<Entity, With<WebviewSource>>,
    mut commands: Commands,
    mut state: ResMut<CefShutdownState>,
    mut pump_controller: Option<NonSendMut<cef_pump_timer::Controller>>,
    _: NonSend<RunOnMainThread>,
) {
    if exits.read().next().is_none() || state.started {
        return;
    }
    let webview_entities: Vec<Entity> = webviews.iter().collect();
    let remaining = shutdown_browsers_and_drain(
        &mut browsers,
        &webview_entities,
        &mut commands,
        &mut state,
        pump_controller.as_deref_mut(),
        std::time::Duration::from_secs(2),
        LifeSpanHandlerBuilder::open_browser_count,
        pump_shutdown_iteration,
        finalize_cef_shutdown,
    );
    if remaining > 0 {
        error!("CEF shutdown skipped with {remaining} browsers still closing");
    }
}

#[allow(clippy::too_many_arguments)]
fn shutdown_browsers_and_drain(
    browsers: &mut Browsers,
    webview_entities: &[Entity],
    commands: &mut Commands,
    state: &mut CefShutdownState,
    pump_controller: Option<&mut cef_pump_timer::Controller>,
    timeout: std::time::Duration,
    mut open_browser_count: impl FnMut() -> usize,
    mut pump_iteration: impl FnMut(),
    mut shutdown_cef: impl FnMut(),
) -> usize {
    if state.started {
        return open_browser_count();
    }
    state.started = true;
    if let Some(controller) = pump_controller {
        controller.stop();
    }
    for &entity in webview_entities {
        browsers.close(&entity);
        commands.entity(entity).try_despawn();
    }
    for entity in browsers.close_all() {
        commands.entity(entity).try_despawn();
    }
    browsers.release_shared_context();
    let deadline = std::time::Instant::now() + timeout;
    while open_browser_count() > 0 && std::time::Instant::now() < deadline {
        pump_iteration();
    }
    let remaining = open_browser_count();
    if remaining == 0 {
        shutdown_cef();
    }
    remaining
}

fn pump_shutdown_iteration() {
    #[cfg(target_os = "macos")]
    objc2::rc::autoreleasepool(|_| {
        cef::do_message_loop_work();
        cef_pump_timer::pump_run_loop_once(0.001);
    });
    #[cfg(not(target_os = "macos"))]
    {
        cef::do_message_loop_work();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

fn finalize_cef_shutdown() {
    #[cfg(target_os = "macos")]
    objc2::rc::autoreleasepool(|_| {
        cef::do_message_loop_work();
        shutdown();
    });
    #[cfg(not(target_os = "macos"))]
    {
        cef::do_message_loop_work();
        shutdown();
    }
}

#[allow(clippy::needless_doctest_main)]
/// On non-macOS platforms, this detects if the current process is a CEF subprocess
/// (renderer, GPU, utility) and exits immediately if so.
///
/// When no separate render process binary is installed, CEF re-launches the main
/// executable as a subprocess. Call this function at the very beginning of `main()`
/// — **before** any Bevy initialization — so that subprocess instances exit
/// immediately without creating a visible window.
///
/// ```no_run
/// fn main() {
///     bevy_cef::prelude::early_exit_if_subprocess();
///     // ... Bevy App setup ...
/// }
/// ```
///
/// If a dedicated render process binary (`bevy_cef_render_process`) is installed
/// next to your executable, this function is unnecessary because CEF will launch
/// that binary instead of re-using the main executable.
///
/// On macOS this function is not available; macOS always uses a separate render
/// process binary.
#[cfg(not(target_os = "macos"))]
pub fn early_exit_if_subprocess() {
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let args = Args::new();
    let mut app = RenderProcessAppBuilder::build();
    let ret = execute_process(
        Some(args.as_main_args()),
        Some(&mut app),
        std::ptr::null_mut(),
    );
    if ret >= 0 {
        std::process::exit(ret);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::prelude::test_support::FakeCloseLog;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    #[test]
    fn shutdown_force_closes_all_tracked_browsers_including_ones_without_webview_source() {
        let mut world = World::new();
        let with_source = world.spawn(WebviewSource::new("https://example.com/")).id();
        let without_source = world.spawn_empty().id();
        let log = Arc::new(Mutex::new(FakeCloseLog::default()));
        let mut browsers = Browsers::default();
        browsers.insert_fake_browser_for_test(with_source, Arc::clone(&log));
        browsers.insert_fake_browser_for_test(without_source, Arc::clone(&log));
        let mut state = CefShutdownState::default();
        let open = Arc::new(AtomicUsize::new(2));
        let pumps = Arc::new(AtomicUsize::new(0));
        let shutdown_calls = Arc::new(AtomicUsize::new(0));

        let webview_entities: Vec<Entity> = world
            .query_filtered::<Entity, With<WebviewSource>>()
            .iter(&world)
            .collect();
        assert_eq!(webview_entities, vec![with_source]);

        let remaining = {
            let mut commands = world.commands();
            let open_read = Arc::clone(&open);
            let open_pump = Arc::clone(&open);
            let pumps_ref = Arc::clone(&pumps);
            let shutdown_ref = Arc::clone(&shutdown_calls);
            shutdown_browsers_and_drain(
                &mut browsers,
                &webview_entities,
                &mut commands,
                &mut state,
                None,
                Duration::from_millis(100),
                move || open_read.load(Ordering::Acquire),
                move || {
                    pumps_ref.fetch_add(1, Ordering::Relaxed);
                    let _ = open_pump
                        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1));
                },
                move || {
                    shutdown_ref.fetch_add(1, Ordering::Relaxed);
                },
            )
        };
        world.flush();

        assert_eq!(remaining, 0);
        assert!(state.started());
        assert_eq!(pumps.load(Ordering::Relaxed), 2);
        assert_eq!(shutdown_calls.load(Ordering::Relaxed), 1);
        assert!(!browsers.has_browser(with_source));
        assert!(!browsers.has_browser(without_source));
        assert!(world.get_entity(with_source).is_err());
        assert!(world.get_entity(without_source).is_err());
        let recorded = log.lock().unwrap();
        assert_eq!(recorded.devtools_closed, 2);
        assert_eq!(
            recorded.force_closes,
            vec![(with_source, true), (without_source, true)]
        );
    }

    #[cfg(all(target_os = "macos", feature = "debug"))]
    #[test]
    fn debug_subprocesses_share_the_hosts_main_bundle() {
        for (executable, expected) in [
            (
                "/tmp/worktree/target/debug/Vmux Dev.app/Contents/MacOS/vmux_desktop",
                "/tmp/worktree/target/debug/Vmux Dev.app",
            ),
            ("/tmp/worktree/target/debug/vmux_desktop", ""),
            ("/tmp/worktree.app-name/target/debug/vmux_desktop", ""),
        ] {
            assert_eq!(
                super::MainBundle(std::path::Path::new(executable)).path(),
                expected
            );
        }
    }
}

mod cef_pump_timer {
    #[cfg(target_os = "macos")]
    use std::os::raw::c_void;
    #[cfg(target_os = "macos")]
    use std::sync::mpsc::Receiver;
    #[cfg(target_os = "macos")]
    use std::sync::{Mutex, OnceLock};
    #[cfg(target_os = "macos")]
    use std::time::{Duration, Instant};

    #[cfg(target_os = "macos")]
    use crate::core::prelude::{MessageLoopTimer, MessageLoopWakePolicy};

    #[cfg(target_os = "macos")]
    const IDLE_PUMP_INTERVAL: Duration = Duration::from_secs(1);

    #[cfg(target_os = "macos")]
    type CFRunLoopRef = *mut c_void;
    #[cfg(target_os = "macos")]
    type CFRunLoopTimerRef = *mut c_void;

    #[cfg(target_os = "macos")]
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFRunLoopCommonModes: *const c_void;
        static kCFRunLoopDefaultMode: *const c_void;
        fn CFRunLoopGetMain() -> CFRunLoopRef;
        fn CFAbsoluteTimeGetCurrent() -> f64;
        fn CFRunLoopAddTimer(rl: CFRunLoopRef, timer: CFRunLoopTimerRef, mode: *const c_void);
        fn CFRunLoopRemoveTimer(rl: CFRunLoopRef, timer: CFRunLoopTimerRef, mode: *const c_void);
        fn CFRunLoopRunInMode(
            mode: *const c_void,
            seconds: f64,
            return_after_source_handled: u8,
        ) -> i32;
        fn CFRunLoopTimerCreate(
            allocator: *const c_void,
            fire_date: f64,
            interval: f64,
            flags: u64,
            order: isize,
            callout: extern "C" fn(CFRunLoopTimerRef, *mut c_void),
            context: *mut c_void,
        ) -> CFRunLoopTimerRef;
        fn CFRunLoopTimerInvalidate(timer: CFRunLoopTimerRef);
        fn CFRelease(cf: *const c_void);
    }

    #[cfg(target_os = "macos")]
    pub fn pump_run_loop_once(seconds: f64) {
        unsafe {
            let _ = CFRunLoopRunInMode(kCFRunLoopDefaultMode, seconds, 1);
        }
    }

    #[cfg(target_os = "macos")]
    struct PumpState {
        receiver: Receiver<MessageLoopTimer>,
        next: Option<MessageLoopTimer>,
        last_pump: Instant,
        wake_policy: MessageLoopWakePolicy,
    }

    #[cfg(target_os = "macos")]
    impl PumpState {
        fn should_pump(&mut self, now: Instant) -> bool {
            while let Ok(timer) = self.receiver.try_recv() {
                self.next = Some(self.next.map_or(timer, |next| next.earliest(timer)));
            }
            let requested = self.next.is_some_and(|timer| timer.is_finished());
            let fallback = now.duration_since(self.last_pump) >= IDLE_PUMP_INTERVAL;
            let wake_allowed =
                now.duration_since(self.last_pump) >= self.wake_policy.min_wake_interval();
            if requested && !wake_allowed {
                return false;
            }
            if !requested && !fallback {
                return false;
            }
            if requested {
                self.next = None;
            }
            self.last_pump = now;
            true
        }
    }

    #[cfg(target_os = "macos")]
    static PUMP_STATE: OnceLock<Mutex<Option<PumpState>>> = OnceLock::new();

    #[cfg(target_os = "macos")]
    static IN_PUMP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    #[cfg(target_os = "macos")]
    struct PumpGuard;

    #[cfg(target_os = "macos")]
    impl Drop for PumpGuard {
        fn drop(&mut self) {
            IN_PUMP.store(false, std::sync::atomic::Ordering::Release);
        }
    }

    #[cfg(target_os = "macos")]
    fn pump_state() -> &'static Mutex<Option<PumpState>> {
        PUMP_STATE.get_or_init(|| Mutex::new(None))
    }

    #[cfg(target_os = "macos")]
    extern "C" fn pump(_timer: CFRunLoopTimerRef, _info: *mut c_void) {
        if IN_PUMP
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .is_err()
        {
            return;
        }
        let _reentrancy_guard = PumpGuard;
        let now = Instant::now();
        let mut guard = pump_state()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(state) = guard.as_mut() else {
            return;
        };
        let should_pump = state.should_pump(now);
        drop(guard);
        if should_pump {
            cef::do_message_loop_work();
        }
    }

    pub struct Controller {
        #[cfg(target_os = "macos")]
        run_loop: CFRunLoopRef,
        #[cfg(target_os = "macos")]
        timer: CFRunLoopTimerRef,
        #[cfg(target_os = "macos")]
        stopped: bool,
    }

    impl Controller {
        pub fn stop(&mut self) {
            #[cfg(target_os = "macos")]
            {
                if self.stopped {
                    return;
                }
                self.stopped = true;
                unsafe {
                    CFRunLoopRemoveTimer(self.run_loop, self.timer, kCFRunLoopCommonModes);
                    CFRunLoopTimerInvalidate(self.timer);
                    CFRelease(self.timer.cast_const());
                }
                pump_state().lock().unwrap().take();
            }
        }
    }

    impl Drop for Controller {
        fn drop(&mut self) {
            self.stop();
        }
    }

    #[cfg(target_os = "macos")]
    pub fn install(
        receiver: Receiver<MessageLoopTimer>,
        wake_policy: MessageLoopWakePolicy,
        interval: f64,
    ) -> Controller {
        let mut state = pump_state().lock().unwrap();
        assert!(state.is_none(), "CEF pump already installed");
        *state = Some(PumpState {
            receiver,
            next: Some(MessageLoopTimer::new(0)),
            last_pump: Instant::now(),
            wake_policy,
        });
        drop(state);
        unsafe {
            let timer = CFRunLoopTimerCreate(
                std::ptr::null(),
                CFAbsoluteTimeGetCurrent() + interval,
                interval,
                0,
                0,
                pump,
                std::ptr::null_mut(),
            );
            assert!(!timer.is_null(), "failed to create CEF CFRunLoop timer");
            let run_loop = CFRunLoopGetMain();
            CFRunLoopAddTimer(run_loop, timer, kCFRunLoopCommonModes);
            Controller {
                run_loop,
                timer,
                stopped: false,
            }
        }
    }

    #[cfg(all(test, target_os = "macos"))]
    mod tests {
        use super::*;

        fn state(receiver: Receiver<MessageLoopTimer>) -> PumpState {
            PumpState {
                receiver,
                next: None,
                last_pump: Instant::now(),
                wake_policy: MessageLoopWakePolicy::default(),
            }
        }

        #[test]
        fn immediate_requests_coalesce_into_one_pump() {
            let (tx, rx) = std::sync::mpsc::channel();
            tx.send(MessageLoopTimer::new(0)).unwrap();
            tx.send(MessageLoopTimer::new(0)).unwrap();
            let mut state = state(rx);
            state.last_pump = Instant::now() - state.wake_policy.min_wake_interval();

            assert!(state.should_pump(Instant::now()));
            assert!(!state.should_pump(Instant::now()));
        }

        #[test]
        fn future_request_waits_for_its_deadline() {
            let (tx, rx) = std::sync::mpsc::channel();
            tx.send(MessageLoopTimer::new(100)).unwrap();
            let mut state = state(rx);

            assert!(!state.should_pump(Instant::now()));
        }

        #[test]
        fn idle_fallback_keeps_cef_alive() {
            let (_tx, rx) = std::sync::mpsc::channel();
            let mut state = state(rx);
            state.last_pump = Instant::now() - IDLE_PUMP_INTERVAL;

            assert!(state.should_pump(Instant::now()));
        }

        #[test]
        fn immediate_requests_follow_the_wake_policy() {
            let (tx, rx) = std::sync::mpsc::channel();
            let mut state = state(rx);
            state
                .wake_policy
                .set_min_wake_interval(Duration::from_millis(100));
            tx.send(MessageLoopTimer::new(0)).unwrap();

            assert!(!state.should_pump(Instant::now()));
            state.last_pump = Instant::now() - Duration::from_millis(100);
            assert!(state.should_pump(Instant::now()));
        }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use core::sync::atomic::{AtomicBool, Ordering};
    use objc2::runtime::{AnyClass, AnyObject, Bool, Sel};
    use objc2::sel;
    use std::os::raw::{c_char, c_void};

    unsafe extern "C" {
        fn class_addMethod(
            cls: *const AnyClass,
            name: Sel,
            imp: *const c_void,
            types: *const c_char,
        ) -> Bool;
    }

    static IS_HANDLING_SEND_EVENT: AtomicBool = AtomicBool::new(false);

    extern "C" fn is_handling_send_event(_: *const AnyObject, _: Sel) -> Bool {
        Bool::new(IS_HANDLING_SEND_EVENT.load(Ordering::Relaxed))
    }

    extern "C" fn set_handling_send_event(_: *const AnyObject, _: Sel, flag: Bool) {
        IS_HANDLING_SEND_EVENT.swap(flag.as_bool(), Ordering::Relaxed);
    }

    pub fn install_cef_app_protocol() {
        unsafe {
            let cls = AnyClass::get(c"NSApplication").expect("NSApplication class not found");
            let sel_name = sel!(isHandlingSendEvent);
            let success = class_addMethod(
                cls as *const AnyClass,
                sel_name,
                is_handling_send_event as *const c_void,
                c"c@:".as_ptr(),
            );
            assert!(
                success.as_bool(),
                "Failed to add isHandlingSendEvent to NSApplication"
            );

            let sel_set = sel!(setHandlingSendEvent:);
            let success2 = class_addMethod(
                cls as *const AnyClass,
                sel_set,
                set_handling_send_event as *const c_void,
                c"v@:c".as_ptr(),
            );
            assert!(
                success2.as_bool(),
                "Failed to add setHandlingSendEvent: to NSApplication"
            );
        }
    }
}
