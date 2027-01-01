use bevy_app::{App, Plugin, PostUpdate, PreUpdate, Startup, Update};
#[cfg(native_host)]
use bevy_ecs::prelude::Res;
use bevy_ecs::prelude::{
    ChildOf, Commands, Discard, Entity, EntityEvent, Has, IntoScheduleConfigs, MessageWriter, Name,
    NonSend, NonSendMut, On, Populated, Query, ResMut, Single, With, Without,
};
use bevy_ecs::query::QueryData;
use bevy_window::{PrimaryWindow, Window};
use vmux_api::UiEventPermissions;
#[cfg(native_host)]
use vmux_ecs::UiPageReady;
use vmux_ecs::{
    FilePath, PageMetadata, UiIpcBlocked, UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision,
    UiIpcPlugin, UiIpcReady, UiReceiveRaw, UiStateFlushSet,
};
use vmux_flex::{ComputedNode, LayoutSystems, WindowViewportPlugin};

pub use components::{
    AttachHostedPage, HostedPage, PageAppearance, PageBounds, PageFocusRequest, PageHostConfig,
    PageHostMode, PageHostSet, PageLifecycle, PageRoot, PageScriptRequest, PageStylesheet,
};
use components::{BackendMode, RegisteredPermissions};
use interaction::PageHostInteractionPlugin;
use present::PageHostPresentPlugin;

use crate::Page;

mod components;
mod interaction;
#[cfg(native_host)]
mod native;
mod present;

#[derive(Default)]
pub struct PageHostPlugin {
    mode: PageHostMode,
    startup_page: Option<&'static Page>,
    config: PageHostConfig,
}

impl PageHostPlugin {
    pub fn new(mode: PageHostMode, config: PageHostConfig) -> Self {
        Self {
            mode,
            startup_page: None,
            config,
        }
    }

    pub fn headless() -> Self {
        Self {
            mode: PageHostMode::Headless,
            startup_page: None,
            config: PageHostConfig::default(),
        }
    }

    pub fn page(mut self, page: &'static Page) -> Self {
        self.startup_page = Some(page);
        self
    }

    pub fn appearance(mut self, appearance: PageAppearance) -> Self {
        self.config.appearance = appearance;
        self
    }

    pub fn stylesheet(mut self, css: impl Into<String>) -> Self {
        self.config.stylesheet = Some(css.into());
        self
    }

    pub fn asset_directory(mut self, directory: impl Into<FilePath>) -> Self {
        self.config.asset_directory = Some(directory.into());
        self
    }
}

impl Plugin for PageHostPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(WindowViewportPlugin);
        #[cfg(native_host)]
        app.add_plugins(crate::WryWebViewPlugin);
        let native_enabled = self.mode == PageHostMode::Auto && cfg!(native_host);
        let existing_mode = app
            .world_mut()
            .query_filtered::<Entity, With<BackendMode>>()
            .iter(app.world())
            .next();
        if let Some(entity) = existing_mode {
            app.world_mut()
                .entity_mut(entity)
                .insert(BackendMode(native_enabled));
        } else {
            app.world_mut().spawn((
                Name::new("Page host backend mode"),
                BackendMode(native_enabled),
            ));
        }
        let existing_config = app
            .world_mut()
            .query_filtered::<Entity, With<PageHostConfig>>()
            .iter(app.world())
            .next();
        if let Some(entity) = existing_config {
            if let Some(mut config) = app.world_mut().get_mut::<PageHostConfig>(entity) {
                *config = self.config.clone();
            }
        } else {
            app.world_mut()
                .spawn((Name::new("Page host config"), self.config.clone()));
        }
        if let Some(page) = self.startup_page
            && let Some(install) = page.contract
        {
            install(app);
        }
        app.init_resource::<RegisteredPermissions>()
            .init_non_send::<crate::PageCatalog>()
            .add_observer(on_discard)
            .add_plugins((PageHostInteractionPlugin, PageHostPresentPlugin))
            .configure_sets(PreUpdate, PageHostSet::Drain)
            .configure_sets(Update, PageHostSet::Manage)
            .configure_sets(
                PostUpdate,
                PageHostSet::Present
                    .after(LayoutSystems::Layout)
                    .after(UiStateFlushSet),
            )
            .add_systems(Startup, attach_startup)
            .add_systems(PreUpdate, drain_events.in_set(PageHostSet::Drain))
            .add_systems(
                Update,
                (ensure_metadata, sync_permissions, unmount_retired, mount)
                    .chain()
                    .in_set(PageHostSet::Manage),
            );
        app.world_mut().non_send_mut::<crate::PageCatalog>().startup = self.startup_page;
        #[cfg(native_host)]
        app.init_non_send::<native::NativeRenderer>()
            .configure_sets(
                PostUpdate,
                PageHostSet::Present.after(crate::WryWebViewSet::Render),
            );
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<UiIpcPlugin>(),
            "PageHostPlugin requires UiIpcPlugin"
        );
    }
}

fn attach_startup(
    catalog: NonSend<crate::PageCatalog>,
    config: Single<&PageHostConfig>,
    primary: Query<Entity, With<PrimaryWindow>>,
    mut commands: Commands,
) {
    let Ok(window) = primary.single() else {
        return;
    };
    let Some(page) = catalog.startup else {
        return;
    };
    let mut page_entity = commands.spawn((
        HostedPage::from(page),
        PageRoot,
        config.appearance,
        ChildOf(window),
    ));
    if let Some(css) = &config.stylesheet {
        page_entity.insert(PageStylesheet(css.clone()));
    }
    if let Some(directory) = &config.asset_directory {
        page_entity.insert(directory.clone());
    }
    let page_id = page_entity.id();
    commands.queue(AttachHostedPage {
        entity: page_id,
        page,
    });
}

fn ensure_metadata(
    pages: Populated<(Entity, &HostedPage), Without<PageMetadata>>,
    mut commands: Commands,
) {
    for (entity, hosted) in &pages {
        commands.entity(entity).try_insert(PageMetadata {
            url: hosted.url.to_string(),
            title: hosted.title.to_string(),
            ..Default::default()
        });
    }
}

fn sync_permissions(
    pages: Query<&HostedPage>,
    mut registered: ResMut<RegisteredPermissions>,
    mut commands: Commands,
) {
    for hosted in &pages {
        let key = (
            hosted.url,
            hosted.document_url,
            hosted.owns_subtree,
            hosted.permissions,
        );
        if !registered.0.insert(key) {
            continue;
        }
        commands.spawn(UiEventPermissions {
            url: hosted.url,
            owns_subtree: hosted.owns_subtree,
            permissions: hosted.permissions,
        });
        if hosted.document_url != hosted.url {
            commands.spawn(UiEventPermissions {
                url: hosted.document_url,
                owns_subtree: hosted.owns_subtree,
                permissions: hosted.permissions,
            });
        }
    }
}

fn on_discard(trigger: On<Discard<HostedPage>>, mut catalog: NonSendMut<crate::PageCatalog>) {
    catalog.hosted.remove(&trigger.event_target());
}

#[derive(QueryData)]
#[query_data(mutable)]
struct MountPage {
    entity: Entity,
    hosted: &'static HostedPage,
    child_of: Option<&'static ChildOf>,
    computed: Option<&'static ComputedNode>,
    stylesheet: Option<&'static PageStylesheet>,
    asset_dir: Option<&'static FilePath>,
    appearance: &'static PageAppearance,
    generation: &'static mut UiIpcGeneration,
    revision: &'static mut UiIpcNavigationRevision,
    epoch: &'static mut UiIpcEpoch,
    bounds: &'static mut PageBounds,
    lifecycle: &'static mut PageLifecycle,
    is_root: Has<PageRoot>,
    blocked: Has<UiIpcBlocked>,
}

fn mount(
    mut pages: Query<MountPage, Without<UiIpcReady>>,
    windows: Query<(Entity, &Window, Has<PrimaryWindow>)>,
    parents: Query<&ChildOf>,
    mode: Single<&BackendMode>,
    #[cfg(native_host)] catalog: NonSend<crate::PageCatalog>,
    #[cfg(native_host)] proxy: Option<Res<bevy_winit::EventLoopProxyWrapper>>,
    #[cfg(native_host)] mut native_pages: native::NativePages,
    mut commands: Commands,
) {
    let native = mode.0;
    for mut page in &mut pages {
        let mut target_window = None;
        let mut current = page.child_of.map(ChildOf::parent);
        while let Some(candidate) = current {
            if windows.contains(candidate) {
                target_window = Some(candidate);
                break;
            }
            current = parents.get(candidate).ok().map(ChildOf::parent);
        }
        if target_window.is_none() && page.is_root {
            target_window = windows
                .iter()
                .find_map(|(id, _, is_primary)| is_primary.then_some(id));
        }
        let resolved_bounds = page
            .computed
            .filter(|node| !vmux_flex::NodeRect::from(*node).is_empty)
            .map(PageBounds::from)
            .or_else(|| {
                target_window
                    .and_then(|window| windows.get(window).ok())
                    .map(|(_, window, _)| PageBounds::from(window))
            })
            .unwrap_or(PageBounds {
                left: 0.0,
                top: 0.0,
                width: 800.0,
                height: 600.0,
            });
        let next_generation = page.generation.0.wrapping_add(1).max(1);
        #[cfg(native_host)]
        if native {
            if native_pages.renderer.pages.contains_key(&page.entity) {
                continue;
            }
            let Some(window_entity) = target_window else {
                continue;
            };
            let Some(page_def) = catalog.hosted.get(&page.entity).copied() else {
                continue;
            };
            let event_proxy = proxy.as_ref().map(|wrapper| (***wrapper).clone());
            match native_pages.mount_page(native::NativePageMount {
                entity: page.entity,
                window: window_entity,
                page: page_def,
                bounds: resolved_bounds,
                appearance: *page.appearance,
                interactive: !page.blocked,
                generation: next_generation,
                stylesheet: page.stylesheet.map(|sheet| sheet.0.clone()),
                asset_directory: page.asset_dir.map(|path| path.as_ref().to_path_buf()),
                proxy: event_proxy,
            }) {
                Ok((nav_rev, webview_state)) => {
                    let ipc_epoch = webview_state.interactive.ipc_epoch.max(1);
                    page.generation.0 = next_generation;
                    page.revision.0 = nav_rev;
                    page.epoch.0 = ipc_epoch;
                    *page.bounds = resolved_bounds;
                    page.lifecycle.mounted = true;
                    page.lifecycle.mount_generation = next_generation;
                    page.lifecycle.navigation_revision = nav_rev;
                    commands
                        .entity(page.entity)
                        .try_insert((webview_state, UiIpcReady));
                }
                Err(error) => {
                    tracing::debug!("vmux_page: deferring mount for {:?}: {error}", page.entity);
                }
            }
            continue;
        }
        let _ = (
            page.hosted,
            page.stylesheet,
            page.asset_dir,
            page.appearance,
            page.blocked,
            native,
        );
        page.generation.0 = next_generation;
        page.revision.0 = page.revision.0.max(1);
        page.epoch.0 = page.epoch.0.max(1);
        *page.bounds = resolved_bounds;
        page.lifecycle.mounted = true;
        page.lifecycle.mount_generation = next_generation;
        page.lifecycle.navigation_revision = page.revision.0;
        commands.entity(page.entity).try_insert(UiIpcReady);
    }
}

#[cfg(native_host)]
fn unmount_retired(
    mut live: Query<
        (Option<&ChildOf>, Has<PageRoot>, Option<&mut PageLifecycle>),
        With<HostedPage>,
    >,
    windows: Query<(Entity, Has<PrimaryWindow>), With<Window>>,
    parents: Query<&ChildOf>,
    mode: Single<&BackendMode>,
    mut native_pages: native::NativePages,
    mut commands: Commands,
) {
    if !mode.0 {
        return;
    }
    let mounted_entities: Vec<Entity> = native_pages.renderer.pages.keys().copied().collect();
    for entity in mounted_entities {
        let should_unmount = match live.get(entity) {
            Err(_) => true,
            Ok((child_of, is_root, _)) => {
                let mut target = None;
                let mut current = child_of.map(ChildOf::parent);
                while let Some(candidate) = current {
                    if windows.contains(candidate) {
                        target = Some(candidate);
                        break;
                    }
                    current = parents.get(candidate).ok().map(ChildOf::parent);
                }
                if target.is_none() && is_root {
                    target = windows
                        .iter()
                        .find_map(|(id, is_primary)| is_primary.then_some(id));
                }
                let mounted_window = native_pages
                    .renderer
                    .pages
                    .get(&entity)
                    .map(|mounted| mounted.window);
                let window_missing = mounted_window.is_some_and(|window| !windows.contains(window));
                let target_changed = target.is_none() || mounted_window != target;
                window_missing || target_changed
            }
        };
        if should_unmount && native_pages.unmount_page(entity) {
            if let Ok((_, _, Some(mut lifecycle))) = live.get_mut(entity) {
                lifecycle.mounted = false;
            }
            if let Ok(mut entity_commands) = commands.get_entity(entity) {
                entity_commands.try_remove::<(
                    UiIpcReady,
                    crate::PageRouteState,
                    crate::PageSurfaceAppearance,
                    crate::PageInteractiveState,
                    crate::PageNavigationCommitted,
                )>();
            }
        }
    }
}

#[cfg(not(native_host))]
fn unmount_retired(_mode: Single<&BackendMode>) {}

#[cfg(native_host)]
fn drain_events(
    mode: Single<&BackendMode>,
    renderer: NonSendMut<native::NativeRenderer>,
    mut lifecycles: Query<(&mut PageLifecycle, &mut UiIpcNavigationRevision)>,
    mut raw_events: MessageWriter<UiReceiveRaw>,
    mut commands: Commands,
) {
    if !mode.0 {
        return;
    }
    while let Ok(event) = renderer.receiver.try_recv() {
        let current_generation = renderer
            .pages
            .get(&event.page)
            .map(|mounted| mounted.generation);
        match event.update {
            native::NativeUpdate::UiEvent(raw) => {
                if current_generation != Some(raw.generation) {
                    continue;
                }
                if let Ok((mut lifecycle, _)) = lifecycles.get_mut(event.page) {
                    lifecycle.ui_events = lifecycle.ui_events.saturating_add(1);
                }
                raw_events.write(raw);
            }
            native::NativeUpdate::Lifecycle { generation, update } => {
                if current_generation != Some(generation) {
                    continue;
                }
                let Ok((mut lifecycle, mut revision)) = lifecycles.get_mut(event.page) else {
                    continue;
                };
                match update {
                    crate::LifecycleUpdate::Ready(rev) => {
                        revision.0 = rev.max(1);
                        lifecycle.navigation_revision = revision.0;
                        commands.trigger(UiPageReady { page: event.page });
                    }
                    crate::LifecycleUpdate::Navigated(rev) => {
                        revision.0 = rev.max(1);
                        lifecycle.navigation_revision = revision.0;
                    }
                    crate::LifecycleUpdate::FrameApplied(_) => {
                        lifecycle.frames_applied = lifecycle.frames_applied.saturating_add(1);
                    }
                    _ => {}
                }
            }
        }
    }
}

#[cfg(not(native_host))]
fn drain_events(
    _mode: Single<&BackendMode>,
    _raw_events: MessageWriter<UiReceiveRaw>,
    _commands: Commands,
) {
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::prelude::{Children, On, Resource, children};
    use bevy_window::{PrimaryWindow, Window};
    use dioxus::prelude::*;
    use rkyv::rancor;
    use vmux_api::{BinEvent, UiStateFrame};
    use vmux_ecs::{UiEmitEvent, UiStateWrite};
    use vmux_flex::FlexPlugin;

    use crate::PageContractPlugin;

    #[vmux_api::ui_state(Default, Eq)]
    struct CounterUiState {
        count: i32,
    }

    #[derive(Resource, Default)]
    struct CapturedEmits(Vec<(&'static str, Vec<u8>)>);

    fn capture_emit(trigger: On<UiEmitEvent>, mut captured: ResMut<CapturedEmits>) {
        captured.0.push((
            trigger.event().id,
            trigger.event().payload.as_ref().to_vec(),
        ));
    }

    #[component]
    fn CounterPageView() -> Element {
        rsx! { div { "counter" } }
    }

    static COUNTER_PAGE: Page = Page {
        url: "app://counter/",
        component: CounterPageView,
        title: "Counter",
        permissions: crate::ContractBinding::<CounterUiState, ()>::PERMISSIONS,
        contract: crate::ContractBinding::<CounterUiState, ()>::INSTALL,
        ..Page::DEFAULT
    };

    static REPLACEMENT_PAGE: Page = Page {
        url: "app://replacement/",
        component: CounterPageView,
        title: "Replacement",
        ..Page::DEFAULT
    };

    #[test]
    fn headless_page_mounts_syncs_window_bounds_delivers_ui_state_and_tears_down() {
        let mut app = App::new();
        app.add_plugins((
            vmux_test::TestCorePlugins,
            FlexPlugin,
            PageHostPlugin::headless(),
            PageContractPlugin::for_page(&COUNTER_PAGE),
        ))
        .init_resource::<CapturedEmits>()
        .add_observer(capture_emit);
        let window = app
            .world_mut()
            .spawn((
                Window {
                    resolution: (900, 640).into(),
                    ..Default::default()
                },
                PrimaryWindow,
                children![(
                    HostedPage::from(&COUNTER_PAGE),
                    PageRoot,
                    PageStylesheet("body{margin:0}".into()),
                )],
            ))
            .id();
        let page = app.world().get::<Children>(window).unwrap()[0];
        app.update();

        assert!(app.world().get::<UiIpcReady>(page).is_some());
        let bounds = *app.world().get::<PageBounds>(page).unwrap();
        assert_eq!(bounds.width, 900.0);
        assert_eq!(bounds.height, 640.0);

        app.world_mut()
            .trigger(UiStateWrite::<CounterUiState>::from_event(
                page,
                &CounterUiState { count: 12 },
            ));
        app.update();

        let captured = app.world().resource::<CapturedEmits>();
        assert_eq!(captured.0.len(), 1);
        assert_eq!(captured.0[0].0, CounterUiState::id());
        let frame =
            rkyv::from_bytes::<UiStateFrame<CounterUiState, CounterUiState>, rancor::Error>(
                &captured.0[0].1,
            )
            .unwrap();
        assert_eq!(frame, UiStateFrame::Snapshot(CounterUiState { count: 12 }));
        assert_eq!(
            app.world().get::<PageLifecycle>(page).unwrap().host_events,
            1
        );

        app.world_mut().trigger(PageScriptRequest {
            page,
            script: "document.body.dataset.ok = '1'".into(),
        });
        app.world_mut().flush();
        assert_eq!(
            app.world()
                .get::<PageLifecycle>(page)
                .unwrap()
                .scripts_evaluated,
            1
        );

        app.world_mut().entity_mut(page).despawn();
        app.update();
        assert!(app.world().get_entity(page).is_err());
    }

    #[test]
    fn blocking_page_advances_epoch_and_defers_ui_state_until_unblocked() {
        let mut app = App::new();
        app.add_plugins((
            vmux_test::TestCorePlugins,
            FlexPlugin,
            PageHostPlugin::headless(),
            PageContractPlugin::for_page(&COUNTER_PAGE),
        ));
        let page = app
            .world_mut()
            .spawn((HostedPage::from(&COUNTER_PAGE), UiIpcBlocked))
            .id();
        app.update();
        let epoch_before = app.world().get::<UiIpcEpoch>(page).unwrap().0;

        app.world_mut()
            .trigger(UiStateWrite::<CounterUiState>::from_event(
                page,
                &CounterUiState { count: 3 },
            ));
        app.update();
        assert_eq!(
            app.world().get::<PageLifecycle>(page).unwrap().host_events,
            0
        );

        app.world_mut().entity_mut(page).remove::<UiIpcBlocked>();
        app.update();
        let epoch_after = app.world().get::<UiIpcEpoch>(page).unwrap().0;
        assert!(epoch_after > epoch_before);
        assert_eq!(
            app.world().get::<PageLifecycle>(page).unwrap().host_events,
            1
        );
    }

    #[test]
    fn non_root_child_page_without_computed_node_tracks_window_resize() {
        let mut app = App::new();
        app.add_plugins((
            vmux_test::TestCorePlugins,
            FlexPlugin,
            PageHostPlugin::headless(),
        ));
        let window = app
            .world_mut()
            .spawn((
                Window {
                    resolution: bevy_window::WindowResolution::new(800, 600),
                    ..Default::default()
                },
                children![HostedPage::from(&COUNTER_PAGE)],
            ))
            .id();
        let page = app.world().get::<Children>(window).unwrap()[0];
        app.update();
        assert_eq!(
            *app.world().get::<PageBounds>(page).unwrap(),
            PageBounds {
                left: 0.0,
                top: 0.0,
                width: 800.0,
                height: 600.0,
            }
        );

        app.world_mut()
            .get_mut::<Window>(window)
            .unwrap()
            .resolution = bevy_window::WindowResolution::new(1024, 768);
        app.update();
        assert_eq!(
            *app.world().get::<PageBounds>(page).unwrap(),
            PageBounds {
                left: 0.0,
                top: 0.0,
                width: 1024.0,
                height: 768.0,
            }
        );
    }

    #[test]
    fn replacing_hosted_page_discards_stale_catalog_entry_and_reattaches_cleanly() {
        let mut app = App::new();
        app.add_plugins((
            vmux_test::TestCorePlugins,
            FlexPlugin,
            PageHostPlugin::headless(),
        ));
        let entity = app.world_mut().spawn_empty().id();
        app.world_mut().commands().queue(AttachHostedPage {
            entity,
            page: &COUNTER_PAGE,
        });
        app.world_mut().flush();
        assert_eq!(
            app.world()
                .non_send::<crate::PageCatalog>()
                .hosted
                .get(&entity)
                .map(|page| page.url),
            Some(COUNTER_PAGE.url)
        );

        app.world_mut()
            .entity_mut(entity)
            .insert(HostedPage::from(&REPLACEMENT_PAGE));
        assert!(
            !app.world()
                .non_send::<crate::PageCatalog>()
                .hosted
                .contains_key(&entity)
        );

        app.world_mut().commands().queue(AttachHostedPage {
            entity,
            page: &REPLACEMENT_PAGE,
        });
        app.world_mut().flush();
        assert_eq!(
            app.world()
                .non_send::<crate::PageCatalog>()
                .hosted
                .get(&entity)
                .map(|page| page.url),
            Some(REPLACEMENT_PAGE.url)
        );

        app.world_mut().entity_mut(entity).despawn();
        assert!(
            !app.world()
                .non_send::<crate::PageCatalog>()
                .hosted
                .contains_key(&entity)
        );
    }

    #[test]
    fn startup_page_mounts_as_child_of_primary_window_with_bounds() {
        let mut app = App::new();
        app.add_plugins((
            vmux_test::TestCorePlugins,
            FlexPlugin,
            PageHostPlugin::headless()
                .page(&COUNTER_PAGE)
                .stylesheet("body{margin:0}"),
        ));
        app.world_mut().spawn((
            Window {
                resolution: (1024, 720).into(),
                ..Default::default()
            },
            PrimaryWindow,
        ));
        app.update();

        let world = app.world_mut();
        let (page, bounds, parent) = world
            .query_filtered::<(Entity, &PageBounds, &ChildOf), With<UiIpcReady>>()
            .single(world)
            .unwrap();
        assert_eq!(bounds.width, 1024.0);
        assert_eq!(bounds.height, 720.0);
        assert!(world.get::<PrimaryWindow>(parent.parent()).is_some());
        assert!(world.get::<HostedPage>(page).is_some());
    }
}
