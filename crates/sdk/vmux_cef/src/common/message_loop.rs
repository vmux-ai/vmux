use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::Duration;

use bevy_app::{App, AppExit, Last, Main, Plugin};
use bevy_ecs::message::MessageReader;
use bevy_ecs::prelude::{
    Commands, Entity, IntoScheduleConfigs, Local, NonSend, NonSendMut, Query, ResMut, Resource,
    With,
};
use bevy_ecs::schedule::common_conditions::on_message;
use bevy_log::error;
use bevy_window::ExitSystems;
use bevy_winit::EventLoopProxyWrapper;
use cef::args::Args;
use cef::{api_hash, sys};
use vmux_time::{ClockHandle, Instant};

use crate::OsCryptKeyProvider;
use crate::RunOnMainThread;
use crate::browser_process::browser_process_handler::EmbeddedConfigSync;
use crate::browser_process::browsers::{close_all_browsers, release_shared_context};
use crate::browser_process::close_browser;
use crate::browser_process::life_span_handler::OPEN_BROWSER_COUNT;
use crate::common::WebviewSource;
use crate::core::prelude::{
    BrowserProcessAppBuilder, Browsers, CommandLineConfig, Extensions, MessageLoopTimer,
    MessageLoopWake, MessageLoopWorkingMaxDelayTimer, MessageLoopWorkingReceiver, WakeProxy,
};
use crate::embedded_page::EmbeddedPageEnvConfig;
use crate::platform::active::{
    MessageLoopPumpController, configure_os_crypt,
    early_exit_if_subprocess as platform_early_exit_if_subprocess, finalize_cef_shutdown,
    initialize_cef_platform, install_message_loop_pump, load_cef_browser_library,
    pump_shutdown_iteration, should_use_bevy_tick_pump, stop_message_loop_pump,
};
use crate::webview::WebviewSet;

pub struct MessageLoopPlugin {
    pub config: CommandLineConfig,
    pub extensions: Extensions,
    pub root_cache_path: Option<String>,
    pub locale: String,
    pub accept_language_list: String,
    pub os_crypt_key_provider: Option<OsCryptKeyProvider>,
    pub embedded_page_config: EmbeddedPageEnvConfig,
    pub embedded_config_sync: EmbeddedConfigSync,
}

#[derive(Resource, Default)]
pub struct ShutdownCefState {
    pub started: bool,
}

impl Plugin for MessageLoopPlugin {
    fn build(&self, app: &mut App) {
        load_cef_browser_library(app);
        if let Some(provider) = self.os_crypt_key_provider {
            configure_os_crypt(provider);
        }

        let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
        let args = Args::new();
        let (tx, rx) = mpsc::channel();

        let wake_proxy: Option<WakeProxy> = if should_use_bevy_tick_pump() {
            app.world()
                .get_resource::<EventLoopProxyWrapper>()
                .map(|wrapper| (**wrapper).clone())
        } else {
            None
        };
        let wake_policy = MessageLoopWake::default();
        let mut cef_app = cef::App::from(BrowserProcessAppBuilder::from((
            tx,
            self.config.clone(),
            self.extensions.clone(),
            self.embedded_page_config.scheme.clone(),
            self.embedded_config_sync.clone(),
            wake_proxy,
            wake_policy.clone(),
        )));

        initialize_cef_platform(
            &args,
            &mut cef_app,
            self.root_cache_path.as_deref(),
            &self.locale,
            &self.accept_language_list,
        );

        app.insert_resource(wake_policy.clone())
            .init_resource::<ShutdownCefState>()
            .insert_non_send(cef_app)
            .insert_non_send(RunOnMainThread)
            .add_systems(
                Last,
                close_all_browsers_then_cef_shutdown
                    .in_set(WebviewSet::Shutdown)
                    .after(ExitSystems)
                    .run_if(on_message::<AppExit>),
            );

        if should_use_bevy_tick_pump() {
            app.insert_non_send(MessageLoopWorkingReceiver(rx))
                .add_systems(Main, cef_do_message_loop_work.before(Main::run_main));
        } else if let Some(controller) = install_message_loop_pump(rx, wake_policy, 1.0 / 60.0) {
            app.insert_non_send(controller);
        }
    }
}

fn cef_do_message_loop_work(
    receiver: NonSend<MessageLoopWorkingReceiver>,
    mut timer: Local<Option<MessageLoopTimer>>,
    mut max_delay_timer: Local<MessageLoopWorkingMaxDelayTimer>,
) {
    while let Ok(t) = receiver.try_recv() {
        timer.replace(t);
    }
    let now = Instant::from(&ClockHandle::default());
    if timer.as_ref().is_some_and(|t| t.0 <= now) || max_delay_timer.0 <= now {
        *max_delay_timer = MessageLoopWorkingMaxDelayTimer::default();
        timer.take();
    }
    cef::do_message_loop_work();
}

struct ShutdownHooks<FOpen, FPump, FShutdown> {
    timeout: Duration,
    open_browser_count: FOpen,
    pump_iteration: FPump,
    shutdown_cef: FShutdown,
}

fn close_all_browsers_then_cef_shutdown(
    mut browsers: NonSendMut<Browsers>,
    mut exits: MessageReader<AppExit>,
    webviews: Query<Entity, With<WebviewSource>>,
    mut commands: Commands,
    mut state: ResMut<ShutdownCefState>,
    mut pump_controller: Option<NonSendMut<MessageLoopPumpController>>,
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
        ShutdownHooks {
            timeout: Duration::from_secs(2),
            open_browser_count: || OPEN_BROWSER_COUNT.load(Ordering::Acquire),
            pump_iteration: pump_shutdown_iteration,
            shutdown_cef: finalize_cef_shutdown,
        },
    );
    if remaining > 0 {
        error!("CEF shutdown skipped with {remaining} browsers still closing");
    }
}

fn shutdown_browsers_and_drain<FOpen, FPump, FShutdown>(
    browsers: &mut Browsers,
    webview_entities: &[Entity],
    commands: &mut Commands,
    state: &mut ShutdownCefState,
    pump_controller: Option<&mut MessageLoopPumpController>,
    mut hooks: ShutdownHooks<FOpen, FPump, FShutdown>,
) -> usize
where
    FOpen: FnMut() -> usize,
    FPump: FnMut(),
    FShutdown: FnMut(),
{
    if state.started {
        return (hooks.open_browser_count)();
    }
    state.started = true;
    if let Some(controller) = pump_controller {
        stop_message_loop_pump(controller);
    }
    for &entity in webview_entities {
        close_browser(browsers, &entity);
        commands.entity(entity).try_despawn();
    }
    for entity in close_all_browsers(browsers) {
        commands.entity(entity).try_despawn();
    }
    release_shared_context(browsers);
    let clock = ClockHandle::default();
    let deadline = Instant::from(&clock) + hooks.timeout;
    while (hooks.open_browser_count)() > 0 && Instant::from(&clock) < deadline {
        (hooks.pump_iteration)();
    }
    let remaining = (hooks.open_browser_count)();
    if remaining == 0 {
        (hooks.shutdown_cef)();
    }
    remaining
}

pub fn early_exit_if_subprocess() {
    platform_early_exit_if_subprocess();
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use bevy_ecs::prelude::{Entity, With, World};

    use super::{ShutdownCefState, ShutdownHooks, shutdown_browsers_and_drain};
    use crate::browser_process::browsers::tests::{FakeCloseLog, insert_fake_browser_for_test};
    use crate::common::WebviewSource;
    use crate::core::prelude::{Browsers, has_browser};

    #[test]
    fn shutdown_force_closes_all_tracked_browsers_including_ones_without_webview_source() {
        let mut world = World::new();
        let with_source = world
            .spawn(WebviewSource::from("https://example.com/"))
            .id();
        let without_source = world.spawn_empty().id();
        let log = Arc::new(Mutex::new(FakeCloseLog::default()));
        let mut browsers = Browsers::default();
        insert_fake_browser_for_test(&mut browsers, with_source, Arc::clone(&log));
        insert_fake_browser_for_test(&mut browsers, without_source, Arc::clone(&log));
        let mut state = ShutdownCefState::default();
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
                ShutdownHooks {
                    timeout: Duration::from_millis(100),
                    open_browser_count: move || open_read.load(Ordering::Acquire),
                    pump_iteration: move || {
                        pumps_ref.fetch_add(1, Ordering::Relaxed);
                        if open_pump.load(Ordering::Acquire) > 0 {
                            open_pump.fetch_sub(1, Ordering::AcqRel);
                        }
                    },
                    shutdown_cef: move || {
                        shutdown_ref.fetch_add(1, Ordering::Relaxed);
                    },
                },
            )
        };
        world.flush();

        assert_eq!(remaining, 0);
        assert!(state.started);
        assert_eq!(pumps.load(Ordering::Relaxed), 2);
        assert_eq!(shutdown_calls.load(Ordering::Relaxed), 1);
        assert!(!has_browser(&browsers, with_source));
        assert!(!has_browser(&browsers, without_source));
        assert!(world.get_entity(with_source).is_err());
        assert!(world.get_entity(without_source).is_err());
        let recorded = log.lock().expect("lock fake close log");
        assert_eq!(recorded.devtools_closed, 2);
        assert_eq!(
            recorded.force_closes,
            vec![(with_source, true), (without_source, true)]
        );
    }
}
