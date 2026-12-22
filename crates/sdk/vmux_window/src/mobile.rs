use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use bevy_app::{App, AppExit, Plugin, PluginsState, Startup};
use bevy_ecs::prelude::{Commands, Entity, On, Res, ResMut, Resource};
use bevy_window::AppLifecycle;
#[cfg(feature = "mobile-native")]
use dioxus::mobile::tao::event::Event;
#[cfg(feature = "mobile-native")]
use dioxus::prelude::*;
use vmux_ecs::{
    PageMetadata, ShutdownPlugin, UiEmitEvent, UiEmitEventOps, UiIpcEpoch, UiIpcGeneration,
    UiIpcNavigationRevision, UiIpcPlugin, UiIpcReady, UiReceiveRaw, UiWireFormat,
};
use vmux_page::{HostedPage, Page, PageAppearance, PageRoot, PageStylesheet, StaticPage};
use vmux_ui::hooks::EventListenerError;
#[cfg(feature = "mobile-native")]
use vmux_ui::transport::HostBinding;
use vmux_ui::transport::{BytesListener, PageHost, TypedListener};

#[derive(Default)]
pub struct MobilePlugin {
    config: MobileConfig,
}

impl MobilePlugin {
    pub fn new(config: MobileConfig) -> Self {
        Self { config }
    }

    pub fn titled(title: impl Into<String>) -> Self {
        Self {
            config: MobileConfig::new(title),
        }
    }

    pub fn headless(title: impl Into<String>) -> Self {
        Self {
            config: MobileConfig::new(title).headless(),
        }
    }

    pub fn page(mut self, page: &'static Page) -> Self {
        self.config = self.config.page(page);
        self
    }

    pub fn page_of<P: StaticPage>(mut self) -> Self {
        self.config = self.config.page_of::<P>();
        self
    }

    pub fn appearance(mut self, appearance: PageAppearance) -> Self {
        self.config = self.config.appearance(appearance);
        self
    }

    pub fn stylesheet(mut self, css: impl Into<String>) -> Self {
        self.config = self.config.stylesheet(css);
        self
    }
}

impl Plugin for MobilePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<AppLifecycle>()
            .insert_resource(ActiveMobileConfig(self.config.clone()))
            .init_resource::<MobilePageSlot>()
            .init_resource::<MobileEmitQueue>()
            .add_systems(Startup, spawn_mobile_page)
            .add_observer(collect_ui_emits);
        if self.config.headless {
            app.set_runner(run_headless);
        } else {
            app.set_runner(run_mobile);
        }
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<ShutdownPlugin>(),
            "MobilePlugin requires ShutdownPlugin"
        );
        assert!(
            app.is_plugin_added::<UiIpcPlugin>(),
            "MobilePlugin requires UiIpcPlugin"
        );
    }
}

#[derive(Clone)]
pub struct MobileConfig {
    pub title: String,
    pub startup_page: Option<&'static Page>,
    pub appearance: PageAppearance,
    pub stylesheet: Option<String>,
    pub headless: bool,
}

impl Default for MobileConfig {
    fn default() -> Self {
        Self {
            title: String::from("Vmux Mobile"),
            startup_page: None,
            appearance: PageAppearance::Dark,
            stylesheet: None,
            headless: false,
        }
    }
}

impl MobileConfig {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Default::default()
        }
    }

    pub fn page(mut self, page: &'static Page) -> Self {
        self.startup_page = Some(page);
        self
    }

    pub fn page_of<P: StaticPage>(self) -> Self {
        self.page(P::PAGE)
    }

    pub fn appearance(mut self, appearance: PageAppearance) -> Self {
        self.appearance = appearance;
        self
    }

    pub fn stylesheet(mut self, css: impl Into<String>) -> Self {
        self.stylesheet = Some(css.into());
        self
    }

    pub fn headless(mut self) -> Self {
        self.headless = true;
        self
    }
}

#[derive(Clone)]
pub struct MobileRuntime(Rc<MobileRuntimeInner>);

impl MobileRuntime {
    pub fn from_app(mut app: App) -> Self {
        while app.plugins_state() == PluginsState::Adding {
            std::thread::yield_now();
        }
        app.finish();
        app.cleanup();
        let config = app
            .world()
            .get_resource::<ActiveMobileConfig>()
            .map(|res| res.0.clone())
            .unwrap_or_default();
        let runtime = Self(Rc::new(MobileRuntimeInner {
            app: RefCell::new(app),
            config,
            listeners: RefCell::new(ListenerRegistry::default()),
            lifecycle: RefCell::new(AppLifecycle::Running),
        }));
        runtime.tick();
        runtime
    }

    pub fn tick(&self) {
        let emits = {
            let Ok(mut app) = self.0.app.try_borrow_mut() else {
                tracing::error!("mobile runtime re-entered while ECS update was active");
                return;
            };
            if app.should_exit().is_some() {
                return;
            }
            app.update();
            app.world_mut()
                .get_resource_mut::<MobileEmitQueue>()
                .map(|mut queue| std::mem::take(&mut queue.0))
                .unwrap_or_default()
        };
        for emit in emits {
            self.0.listeners.borrow_mut().deliver(emit);
        }
    }

    pub fn page(&self) -> Option<&'static Page> {
        self.0.config.startup_page
    }

    pub fn stylesheet(&self) -> Option<&str> {
        self.0.config.stylesheet.as_deref()
    }

    pub fn appearance(&self) -> PageAppearance {
        self.0.config.appearance
    }

    pub fn report_lifecycle(&self, lifecycle: AppLifecycle) {
        *self.0.lifecycle.borrow_mut() = lifecycle;
        if let Ok(mut app) = self.0.app.try_borrow_mut() {
            app.world_mut().write_message(lifecycle);
        }
    }

    #[cfg(feature = "mobile-native")]
    fn install_ui_slot(&self) {
        with_ui_runtime(|slot| *slot = Some(self.clone()));
    }

    #[cfg(feature = "mobile-native")]
    fn current_ui() -> Self {
        with_ui_runtime(|slot| {
            slot.as_ref()
                .expect("mobile host runtime must be installed before Dioxus launches")
                .clone()
        })
    }
}

impl PageHost for MobileRuntime {
    fn send(&self, id: &str, bytes: &[u8]) -> Result<(), EventListenerError> {
        let queued = {
            let Ok(mut app) = self.0.app.try_borrow_mut() else {
                return Err(EventListenerError::NoHost);
            };
            let Some(handle) = app
                .world()
                .get_resource::<MobilePageSlot>()
                .and_then(|slot| slot.0.clone())
            else {
                return Err(EventListenerError::NoHost);
            };
            app.world_mut().write_message(UiReceiveRaw {
                page: handle.entity,
                id: id.to_string(),
                payload: bytes.to_vec(),
                format: UiWireFormat::Binary,
                page_url: handle.url,
                generation: 1,
                navigation_revision: 1,
                ipc_epoch: 1,
            });
            true
        };
        if queued {
            self.tick();
        }
        Ok(())
    }

    fn listen(&self, id: &str, on_bytes: BytesListener) -> Result<(), EventListenerError> {
        self.0.listeners.borrow_mut().register_bytes(id, on_bytes);
        Ok(())
    }

    fn listen_typed(&self, id: &str, on_value: TypedListener) -> Result<bool, EventListenerError> {
        self.0.listeners.borrow_mut().register_typed(id, on_value);
        Ok(true)
    }
}

struct MobileRuntimeInner {
    app: RefCell<App>,
    config: MobileConfig,
    listeners: RefCell<ListenerRegistry>,
    lifecycle: RefCell<AppLifecycle>,
}

#[derive(Resource)]
struct ActiveMobileConfig(MobileConfig);

#[derive(Clone)]
struct MobilePageHandle {
    entity: Entity,
    url: String,
}

#[derive(Resource, Default)]
struct MobilePageSlot(Option<MobilePageHandle>);

#[derive(Clone)]
struct MobileUiEmit {
    id: &'static str,
    bytes: Arc<[u8]>,
    typed: Option<Arc<dyn Any + Send + Sync>>,
}

#[derive(Resource, Default)]
struct MobileEmitQueue(Vec<MobileUiEmit>);

#[derive(Default)]
struct ListenerRegistry {
    bytes: HashMap<String, Vec<BytesListener>>,
    typed: HashMap<String, Vec<TypedListener>>,
}

impl ListenerRegistry {
    fn register_bytes(&mut self, id: &str, listener: BytesListener) {
        self.bytes.entry(id.to_string()).or_default().push(listener);
    }

    fn register_typed(&mut self, id: &str, listener: TypedListener) {
        self.typed.entry(id.to_string()).or_default().push(listener);
    }

    fn deliver(&mut self, emit: MobileUiEmit) {
        let key = emit.id.to_string();
        let mut delivered_typed = false;
        if let Some(value) = &emit.typed
            && let Some(mut listeners) = self.typed.remove(&key)
        {
            delivered_typed = !listeners.is_empty();
            listeners.retain_mut(|listener| listener(value.as_ref()));
            if !listeners.is_empty() {
                self.typed.insert(key.clone(), listeners);
            }
        }
        if !delivered_typed && let Some(mut listeners) = self.bytes.remove(&key) {
            listeners.retain_mut(|listener| listener(&emit.bytes));
            if !listeners.is_empty() {
                self.bytes.insert(key, listeners);
            }
        }
    }
}

fn spawn_mobile_page(
    config: Res<ActiveMobileConfig>,
    mut slot: ResMut<MobilePageSlot>,
    mut commands: Commands,
) {
    let Some(page) = config.0.startup_page else {
        return;
    };
    commands.spawn(page.page_permissions());
    let mut entity_commands = commands.spawn((
        HostedPage::new(page),
        PageRoot,
        config.0.appearance,
        PageMetadata {
            url: page.url.to_string(),
            title: page.title.to_string(),
            ..Default::default()
        },
        UiIpcGeneration(1),
        UiIpcNavigationRevision(1),
        UiIpcEpoch(1),
        UiIpcReady,
    ));
    if let Some(css) = &config.0.stylesheet {
        entity_commands.insert(PageStylesheet(css.clone()));
    }
    slot.0 = Some(MobilePageHandle {
        entity: entity_commands.id(),
        url: page.url.to_string(),
    });
}

fn collect_ui_emits(
    trigger: On<UiEmitEvent>,
    slot: Res<MobilePageSlot>,
    mut queue: ResMut<MobileEmitQueue>,
) {
    let event = trigger.event();
    if !slot
        .0
        .as_ref()
        .is_some_and(|handle| handle.entity == event.target)
    {
        return;
    }
    let ops = UiEmitEventOps(event);
    let bytes = Arc::clone(ops.payload());
    let typed = ops.typed_payload().cloned();
    event.receipt.mark_delivered();
    queue.0.push(MobileUiEmit {
        id: event.id,
        bytes,
        typed,
    });
}

fn run_headless(app: App) -> AppExit {
    let runtime = MobileRuntime::from_app(app);
    runtime.tick();
    AppExit::Success
}

#[cfg(feature = "mobile-native")]
fn run_mobile(app: App) -> AppExit {
    let runtime = MobileRuntime::from_app(app);
    runtime.install_ui_slot();
    let background = match runtime.appearance() {
        PageAppearance::Light => (248, 249, 250, 255),
        PageAppearance::Dark | PageAppearance::System => (10, 10, 10, 255),
    };
    let event_runtime = runtime.clone();
    let config = dioxus::mobile::Config::new()
        .with_background_color(background)
        .with_custom_event_handler(move |event, _| match event {
            Event::Resumed => {
                event_runtime.report_lifecycle(AppLifecycle::Running);
                event_runtime.tick();
            }
            Event::Suspended => {
                event_runtime.report_lifecycle(AppLifecycle::Suspended);
                event_runtime.tick();
            }
            Event::MainEventsCleared => event_runtime.tick(),
            _ => {}
        });
    dioxus::LaunchBuilder::mobile()
        .with_cfg(config)
        .launch(MobilePageRoot);
    AppExit::Success
}

#[cfg(not(feature = "mobile-native"))]
fn run_mobile(app: App) -> AppExit {
    run_headless(app)
}

#[cfg(feature = "mobile-native")]
#[component]
fn MobilePageRoot() -> Element {
    let runtime = use_context_provider(MobileRuntime::current_ui);
    use_context_provider({
        let host = runtime.clone();
        move || HostBinding(Rc::new(host))
    });
    let stylesheet = runtime.stylesheet().map(str::to_string);
    let body = runtime
        .page()
        .map(|page| (page.component)())
        .unwrap_or_else(|| rsx! {});
    rsx! {
        if let Some(css) = stylesheet {
            style { "{css}" }
        }
        {body}
    }
}

#[cfg(feature = "mobile-native")]
fn with_ui_runtime<R>(f: impl FnOnce(&mut Option<MobileRuntime>) -> R) -> R {
    thread_local! {
        static UI_RUNTIME: RefCell<Option<MobileRuntime>> = const { RefCell::new(None) };
    }
    UI_RUNTIME.with_borrow_mut(f)
}

#[cfg(test)]
mod tests;
