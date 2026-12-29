use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::mem;
use std::rc::Rc;
use std::sync::Arc;
use std::thread;

use crate::{AttachHostedPage, HostedPage, Page, PageAppearance, PageRoot, PageStylesheet};
use bevy_app::{App, AppExit, Plugin, PluginsState, Startup};
use bevy_ecs::prelude::{Commands, Component, Entity, Name, NonSend, NonSendMut, On, Single, With};
use bevy_window::AppLifecycle;
#[cfg(feature = "mobile-native")]
use dioxus::mobile::tao::event::Event;
#[cfg(feature = "mobile-native")]
use dioxus::mobile::{Config as DioxusMobileConfig, launch};
#[cfg(feature = "mobile-native")]
use dioxus::prelude::*;
use vmux_ecs::{
    PageMetadata, ShutdownPlugin, UiEmitEvent, UiIpcEpoch, UiIpcGeneration,
    UiIpcNavigationRevision, UiIpcPlugin, UiIpcReady, UiReceiveRaw, UiWireFormat,
};
use vmux_ui::hooks::EventListenerError;
use vmux_ui::transport::{BytesListener, HostBinding, PageHost, TypedListener};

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

    pub fn appearance(mut self, appearance: PageAppearance) -> Self {
        self.config = self.config.appearance(appearance);
        self
    }

    pub fn stylesheet(mut self, css: impl Into<String>) -> Self {
        self.config = self.config.stylesheet(css);
        self
    }

    fn run_headless(app: App) -> AppExit {
        let runtime = MobileRuntime::from_app(app);
        runtime.tick();
        AppExit::Success
    }

    #[cfg(feature = "mobile-native")]
    fn run_mobile(app: App) -> AppExit {
        let runtime = MobileRuntime::from_app(app);
        let background = match runtime.appearance() {
            PageAppearance::Light => (248, 249, 250, 255),
            PageAppearance::Dark | PageAppearance::System => (10, 10, 10, 255),
        };
        let event_runtime = runtime.clone();
        let config = DioxusMobileConfig::new()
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
        let mut virtual_dom = VirtualDom::new(MobilePageRoot);
        virtual_dom.insert_any_root_context(Box::new(runtime.clone()));
        virtual_dom.insert_any_root_context(Box::new(HostBinding::from(runtime)));
        launch::launch_virtual_dom(virtual_dom, config)
    }

    #[cfg(not(feature = "mobile-native"))]
    fn run_mobile(app: App) -> AppExit {
        Self::run_headless(app)
    }
}

impl Plugin for MobilePlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<crate::PageCatalog>()
            .init_non_send::<MobileEmitQueue>()
            .add_message::<AppLifecycle>()
            .add_systems(Startup, spawn_startup)
            .add_observer(collect_ui_emits);
        app.world_mut()
            .non_send_mut::<crate::PageCatalog>()
            .set_startup(self.config.startup_page);
        let active_config = ActiveMobileConfig::from(&self.config);
        let existing_config = app
            .world_mut()
            .query_filtered::<Entity, With<ActiveMobileConfig>>()
            .iter(app.world())
            .next();
        if let Some(entity) = existing_config {
            if let Some(mut config) = app.world_mut().get_mut::<ActiveMobileConfig>(entity) {
                *config = active_config;
            }
        } else {
            app.world_mut()
                .spawn((Name::new("Active mobile config"), active_config));
        }
        if app
            .world_mut()
            .query_filtered::<Entity, With<MobilePageSlot>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Mobile page slot"), MobilePageSlot::default()));
        }
        if let Some(page) = self.config.startup_page {
            page.register_contract(app);
        }
        if self.config.headless {
            app.set_runner(Self::run_headless);
        } else {
            app.set_runner(Self::run_mobile);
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
            thread::yield_now();
        }
        app.finish();
        app.cleanup();
        let startup_page = app
            .world()
            .get_non_send::<crate::PageCatalog>()
            .and_then(crate::PageCatalog::startup);
        let config = app
            .world_mut()
            .query::<&ActiveMobileConfig>()
            .iter(app.world())
            .next()
            .map(|res| MobileConfig {
                title: res.title.clone(),
                startup_page,
                appearance: res.appearance,
                stylesheet: res.stylesheet.clone(),
                headless: res.headless,
            })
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
                .get_non_send_mut::<MobileEmitQueue>()
                .map(|mut queue| mem::take(&mut queue.0))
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
}

impl From<MobileRuntime> for HostBinding {
    fn from(runtime: MobileRuntime) -> Self {
        let send_runtime = runtime.clone();
        let listen_runtime = runtime.clone();
        let typed_runtime = runtime;
        HostBinding::new(PageHost {
            send: Box::new(move |id, bytes| {
                let queued = {
                    let Ok(mut app) = send_runtime.0.app.try_borrow_mut() else {
                        return Err(EventListenerError::NoHost);
                    };
                    let Some(handle) = app
                        .world_mut()
                        .query::<&MobilePageSlot>()
                        .iter(app.world())
                        .next()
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
                    send_runtime.tick();
                }
                Ok(())
            }),
            listen: Box::new(move |id, on_bytes| {
                listen_runtime
                    .0
                    .listeners
                    .borrow_mut()
                    .register_bytes(id, on_bytes);
                Ok(())
            }),
            listen_typed: Some(Box::new(move |id, on_value| {
                typed_runtime
                    .0
                    .listeners
                    .borrow_mut()
                    .register_typed(id, on_value);
                Ok(true)
            })),
            ..PageHost::default()
        })
    }
}

struct MobileRuntimeInner {
    app: RefCell<App>,
    config: MobileConfig,
    listeners: RefCell<ListenerRegistry>,
    lifecycle: RefCell<AppLifecycle>,
}

#[derive(Component, Clone)]
struct ActiveMobileConfig {
    title: String,
    appearance: PageAppearance,
    stylesheet: Option<String>,
    headless: bool,
}

impl From<&MobileConfig> for ActiveMobileConfig {
    fn from(config: &MobileConfig) -> Self {
        Self {
            title: config.title.clone(),
            appearance: config.appearance,
            stylesheet: config.stylesheet.clone(),
            headless: config.headless,
        }
    }
}

#[derive(Clone)]
struct MobilePageHandle {
    entity: Entity,
    url: String,
}

#[derive(Component, Default)]
struct MobilePageSlot(Option<MobilePageHandle>);

#[derive(Clone)]
struct MobileUiEmit {
    id: &'static str,
    bytes: Arc<[u8]>,
    typed: Option<Arc<dyn Any + Send + Sync>>,
}

#[derive(Default)]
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

fn spawn_startup(
    catalog: NonSend<crate::PageCatalog>,
    config: Single<&ActiveMobileConfig>,
    mut slot: Single<&mut MobilePageSlot>,
    mut commands: Commands,
) {
    let Some(page) = catalog.startup() else {
        return;
    };
    commands.spawn(page.page_permissions());
    let mut entity_commands = commands.spawn((
        HostedPage::new(page),
        PageRoot,
        config.appearance,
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
    if let Some(css) = &config.stylesheet {
        entity_commands.insert(PageStylesheet(css.clone()));
    }
    let page_id = entity_commands.id();
    commands.queue(AttachHostedPage {
        entity: page_id,
        page,
    });
    slot.0 = Some(MobilePageHandle {
        entity: page_id,
        url: page.url.to_string(),
    });
}

fn collect_ui_emits(
    trigger: On<UiEmitEvent>,
    slot: Single<&MobilePageSlot>,
    mut queue: NonSendMut<MobileEmitQueue>,
) {
    let event = trigger.event();
    if !slot
        .0
        .as_ref()
        .is_some_and(|handle| handle.entity == event.target)
    {
        return;
    }
    let bytes = Arc::from(&event.payload);
    let typed = event
        .payload
        .typed
        .as_ref()
        .map(|(typed, _)| Arc::clone(typed));
    event.receipt.mark_delivered();
    queue.0.push(MobileUiEmit {
        id: event.id,
        bytes,
        typed,
    });
}

#[cfg(feature = "mobile-native")]
#[component]
fn MobilePageRoot() -> Element {
    let runtime = use_context::<MobileRuntime>();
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

#[cfg(test)]
mod tests;
