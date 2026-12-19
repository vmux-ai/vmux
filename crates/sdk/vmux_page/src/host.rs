use bevy_app::{App, Plugin, PostUpdate, PreUpdate, Update};
use bevy_ecs::prelude::{
    Changed, ChildOf, Commands, Entity, Has, IntoScheduleConfigs, MessageWriter, Query, Res,
    ResMut, With, Without,
};
#[cfg(native_host)]
use bevy_ecs::prelude::{NonSend, NonSendMut};
use vmux_api::UiEventPermissions;
#[cfg(native_host)]
use vmux_ecs::UiPageReady;
use vmux_ecs::{
    FilePath, PageMetadata, UiIpcBlocked, UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision,
    UiIpcPlugin, UiIpcReady, UiReceiveRaw, UiStateFlushSet,
};
use vmux_flex::{ComputedNode, FlexPlugin, LayoutSystems, WindowViewportPlugin};

use components::{BackendMode, RegisteredPermissions, TargetWindows};
pub use components::{
    HostedPage, PageAppearance, PageBounds, PageFocusRequest, PageHostMode, PageHostSet,
    PageLifecycle, PageRoot, PageScriptRequest, PageStylesheet,
};
use interaction::PageHostInteractionPlugin;

mod components;
mod interaction;

#[derive(Default)]
pub struct PageHostPlugin {
    mode: PageHostMode,
}

impl PageHostPlugin {
    pub fn headless() -> Self {
        Self {
            mode: PageHostMode::Headless,
        }
    }
}

impl Plugin for PageHostPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<UiIpcPlugin>() {
            app.add_plugins(UiIpcPlugin);
        }
        if !app.is_plugin_added::<FlexPlugin>() {
            app.add_plugins(FlexPlugin);
        }
        if !app.is_plugin_added::<WindowViewportPlugin>() {
            app.add_plugins(WindowViewportPlugin);
        }
        #[cfg(native_host)]
        if !app.is_plugin_added::<crate::WryWebViewPlugin>() {
            app.add_plugins(crate::WryWebViewPlugin);
        }
        let native_enabled = self.mode == PageHostMode::Auto && cfg!(native_host);
        app.insert_resource(BackendMode(native_enabled))
            .init_resource::<RegisteredPermissions>()
            .add_plugins(PageHostInteractionPlugin)
            .configure_sets(PreUpdate, PageHostSet::Drain)
            .configure_sets(Update, PageHostSet::Manage)
            .configure_sets(
                PostUpdate,
                PageHostSet::Present
                    .after(LayoutSystems::Layout)
                    .after(UiStateFlushSet),
            )
            .add_systems(PreUpdate, drain_events.in_set(PageHostSet::Drain))
            .add_systems(
                Update,
                (ensure_metadata, sync_permissions, unmount_retired, mount)
                    .chain()
                    .in_set(PageHostSet::Manage),
            )
            .add_systems(
                PostUpdate,
                (sync_bounds, render).chain().in_set(PageHostSet::Present),
            );
        #[cfg(native_host)]
        app.init_non_send::<crate::driver::NativeRenderer>()
            .configure_sets(
                PostUpdate,
                PageHostSet::Present.after(crate::WryWebViewSet::Render),
            )
            .add_systems(
                PostUpdate,
                sync_appearance.before(crate::WryWebViewSet::Sync),
            );
        #[cfg(not(native_host))]
        app.add_systems(PostUpdate, sync_appearance.in_set(PageHostSet::Present));
    }
}

fn ensure_metadata(
    pages: Query<(Entity, &HostedPage), Without<PageMetadata>>,
    mut commands: Commands,
) {
    for (entity, hosted) in &pages {
        let page = hosted.page;
        commands.entity(entity).try_insert(PageMetadata {
            url: page.url.to_string(),
            title: page.title.to_string(),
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
        let page = hosted.page;
        let key = std::ptr::from_ref(page) as usize;
        if !registered.0.insert(key) {
            continue;
        }
        commands.spawn(page.page_permissions());
        if page.document_url() != page.url {
            commands.spawn(UiEventPermissions {
                url: page.document_url(),
                owns_subtree: page.owns_subtree,
                permissions: page.permissions,
            });
        }
    }
}

type UnmountedPages<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static HostedPage,
        Option<&'static ChildOf>,
        Option<&'static ComputedNode>,
        Option<&'static PageStylesheet>,
        Option<&'static FilePath>,
        &'static PageAppearance,
        &'static mut UiIpcGeneration,
        &'static mut UiIpcNavigationRevision,
        &'static mut UiIpcEpoch,
        &'static mut PageBounds,
        &'static mut PageLifecycle,
        Has<PageRoot>,
        Has<UiIpcBlocked>,
    ),
    Without<UiIpcReady>,
>;

#[allow(clippy::too_many_arguments)]
fn mount(
    mut pages: UnmountedPages,
    windows: TargetWindows,
    mode: Res<BackendMode>,
    #[cfg(native_host)] proxy: Option<Res<bevy_winit::EventLoopProxyWrapper>>,
    #[cfg(native_host)] mut renderer: NonSendMut<crate::driver::NativeRenderer>,
    #[cfg(native_host)] mut views: NonSendMut<crate::WryWebViews>,
    mut commands: Commands,
) {
    let native = mode.0;
    for (
        entity,
        hosted,
        child_of,
        computed,
        stylesheet,
        asset_dir,
        appearance,
        mut generation,
        mut revision,
        mut epoch,
        mut bounds,
        mut lifecycle,
        is_root,
        blocked,
    ) in &mut pages
    {
        let target_window = windows.target(child_of, is_root);
        let resolved_bounds = computed
            .filter(|node| !vmux_flex::ComputedNodeOps(node).is_empty())
            .map(PageBounds::from_computed)
            .or_else(|| {
                target_window
                    .and_then(|window| windows.get(window))
                    .map(PageBounds::from_window)
            })
            .unwrap_or(PageBounds {
                left: 0.0,
                top: 0.0,
                width: 800.0,
                height: 600.0,
            });
        let next_generation = generation.0.wrapping_add(1).max(1);
        #[cfg(native_host)]
        if native {
            if renderer.contains(entity) {
                continue;
            }
            let Some(window_entity) = target_window else {
                continue;
            };
            let event_proxy = proxy.as_ref().map(|wrapper| (***wrapper).clone());
            match crate::driver::NativeRendererDriver::mount_page(
                &mut renderer,
                &mut views,
                entity,
                window_entity,
                hosted.page,
                resolved_bounds,
                *appearance,
                !blocked,
                next_generation,
                stylesheet.map(|sheet| sheet.0.clone()),
                asset_dir.map(|path| vmux_ecs::FilePathOps(path).as_path().to_path_buf()),
                event_proxy,
            ) {
                Ok((nav_rev, webview_state)) => {
                    let ipc_epoch = webview_state.interactive.ipc_epoch.max(1);
                    generation.0 = next_generation;
                    revision.0 = nav_rev;
                    epoch.0 = ipc_epoch;
                    *bounds = resolved_bounds;
                    lifecycle.mounted = true;
                    lifecycle.mount_generation = next_generation;
                    lifecycle.navigation_revision = nav_rev;
                    commands
                        .entity(entity)
                        .try_insert((webview_state, UiIpcReady));
                }
                Err(error) => {
                    tracing::debug!("vmux_page: deferring mount for {entity:?}: {error}");
                }
            }
            continue;
        }
        let _ = (hosted, stylesheet, asset_dir, appearance, blocked, native);
        generation.0 = next_generation;
        revision.0 = revision.0.max(1);
        epoch.0 = epoch.0.max(1);
        *bounds = resolved_bounds;
        lifecycle.mounted = true;
        lifecycle.mount_generation = next_generation;
        lifecycle.navigation_revision = revision.0;
        commands.entity(entity).try_insert(UiIpcReady);
    }
}

#[cfg(native_host)]
#[allow(clippy::type_complexity)]
fn unmount_retired(
    mut live: Query<
        (Option<&ChildOf>, Has<PageRoot>, Option<&mut PageLifecycle>),
        With<HostedPage>,
    >,
    windows: TargetWindows,
    mode: Res<BackendMode>,
    mut renderer: NonSendMut<crate::driver::NativeRenderer>,
    mut views: NonSendMut<crate::WryWebViews>,
    mut commands: Commands,
) {
    if !mode.0 {
        return;
    }
    for entity in renderer.mounted_entities() {
        let should_unmount = match live.get(entity) {
            Err(_) => true,
            Ok((child_of, is_root, _)) => {
                let target = windows.target(child_of, is_root);
                let mounted_window = renderer.window_of(entity);
                let window_missing = mounted_window.is_some_and(|window| !windows.contains(window));
                let target_changed = target.is_none() || mounted_window != target;
                window_missing || target_changed
            }
        };
        if should_unmount
            && crate::driver::NativeRendererDriver::unmount_page(&mut renderer, &mut views, entity)
        {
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
fn unmount_retired(_mode: Res<BackendMode>) {}

type BoundsQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static ChildOf>,
        Option<&'static ComputedNode>,
        Has<PageRoot>,
        &'static mut PageBounds,
    ),
    (With<HostedPage>, With<UiIpcReady>),
>;

fn sync_bounds(
    mut pages: BoundsQuery,
    windows: TargetWindows,
    mode: Res<BackendMode>,
    #[cfg(native_host)] mut renderer: NonSendMut<crate::driver::NativeRenderer>,
    #[cfg(native_host)] views: NonSend<crate::WryWebViews>,
) {
    for (entity, child_of, computed, is_root, mut bounds) in &mut pages {
        let next = if let Some(node) =
            computed.filter(|node| !vmux_flex::ComputedNodeOps(node).is_empty())
        {
            PageBounds::from_computed(node)
        } else {
            let Some(window) = windows
                .target(child_of, is_root)
                .and_then(|id| windows.get(id))
            else {
                continue;
            };
            PageBounds::from_window(window)
        };
        if *bounds != next {
            *bounds = next;
            #[cfg(native_host)]
            if mode.0 {
                crate::driver::NativeRendererDriver::set_page_bounds(
                    &mut renderer,
                    &views,
                    entity,
                    next,
                );
            }
            let _ = (entity, &mode);
        }
    }
}

#[cfg(native_host)]
type ChangedAppearanceQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static PageAppearance,
        &'static mut crate::PageSurfaceAppearance,
    ),
    (With<HostedPage>, With<UiIpcReady>, Changed<PageAppearance>),
>;

#[cfg(not(native_host))]
type ChangedAppearanceQuery<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static PageAppearance),
    (With<HostedPage>, With<UiIpcReady>, Changed<PageAppearance>),
>;

#[cfg(native_host)]
fn sync_appearance(mut pages: ChangedAppearanceQuery, mode: Res<BackendMode>) {
    if !mode.0 {
        return;
    }
    for (appearance, mut surface_appearance) in &mut pages {
        let next = crate::driver::NativeRendererDriver::to_webview_appearance(*appearance);
        if surface_appearance.0 != next {
            surface_appearance.0 = next;
        }
    }
}

#[cfg(not(native_host))]
fn sync_appearance(pages: ChangedAppearanceQuery, mode: Res<BackendMode>) {
    for (entity, appearance) in &pages {
        let _ = (entity, appearance, &mode);
    }
}

fn render(
    mut lifecycles: Query<&mut PageLifecycle, (With<HostedPage>, With<UiIpcReady>)>,
    mode: Res<BackendMode>,
    #[cfg(native_host)] views: NonSend<crate::WryWebViews>,
) {
    #[cfg(native_host)]
    if mode.0 {
        for view in views.active.values() {
            view.flush_dom();
        }
    }
    let _ = &mode;
    for mut lifecycle in &mut lifecycles {
        lifecycle.renders = lifecycle.renders.saturating_add(1);
    }
}

#[cfg(native_host)]
fn drain_events(
    mode: Res<BackendMode>,
    renderer: NonSendMut<crate::driver::NativeRenderer>,
    mut lifecycles: Query<(&mut PageLifecycle, &mut UiIpcNavigationRevision)>,
    mut raw_events: MessageWriter<UiReceiveRaw>,
    mut commands: Commands,
) {
    if !mode.0 {
        return;
    }
    for event in renderer.drain() {
        match event.update {
            crate::driver::NativeUpdate::UiEvent(raw) => {
                if renderer.generation_of(event.page) != Some(raw.generation) {
                    continue;
                }
                if let Ok((mut lifecycle, _)) = lifecycles.get_mut(event.page) {
                    lifecycle.ui_events = lifecycle.ui_events.saturating_add(1);
                }
                raw_events.write(raw);
            }
            crate::driver::NativeUpdate::Lifecycle { generation, update } => {
                if renderer.generation_of(event.page) != Some(generation) {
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
    _mode: Res<BackendMode>,
    _raw_events: MessageWriter<UiReceiveRaw>,
    _commands: Commands,
) {
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::prelude::{On, Resource};
    use bevy_window::{PrimaryWindow, Window};
    use dioxus::prelude::*;
    use vmux_api::{BinEvent, UiStateFrame};
    use vmux_ecs::{UiEmitEvent, UiStatePlugin, UiStateWrite};

    use crate::Page;

    #[vmux_api::ui_state(Default, Eq)]
    struct CounterUiState {
        count: i32,
    }

    #[derive(Resource, Default)]
    struct CapturedEmits(Vec<(&'static str, Vec<u8>)>);

    fn capture_emit(trigger: On<UiEmitEvent>, mut captured: ResMut<CapturedEmits>) {
        captured.0.push((
            trigger.event().id,
            vmux_ecs::UiEmitEventOps(trigger.event()).payload().to_vec(),
        ));
    }

    #[component]
    fn CounterPageView() -> Element {
        rsx! { div { "counter" } }
    }

    static COUNTER_PAGE: Page = Page {
        permissions: &[CounterUiState::PERMISSION],
        ..Page::pane("app://counter/", CounterPageView).titled("Counter")
    };

    #[test]
    fn headless_page_mounts_syncs_window_bounds_delivers_ui_state_and_tears_down() {
        let mut app = App::new();
        app.add_plugins((
            PageHostPlugin::headless(),
            UiStatePlugin::<CounterUiState>::default(),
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
            ))
            .id();
        let page = app
            .world_mut()
            .spawn((
                HostedPage::new(&COUNTER_PAGE),
                PageRoot,
                PageStylesheet("body{margin:0}".into()),
                ChildOf(window),
            ))
            .id();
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
        let frame = rkyv::from_bytes::<
            UiStateFrame<CounterUiState, CounterUiState>,
            rkyv::rancor::Error,
        >(&captured.0[0].1)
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
            PageHostPlugin::headless(),
            UiStatePlugin::<CounterUiState>::default(),
        ));
        let page = app
            .world_mut()
            .spawn((HostedPage::new(&COUNTER_PAGE), UiIpcBlocked))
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
        app.add_plugins(PageHostPlugin::headless());
        let window = app
            .world_mut()
            .spawn(Window {
                resolution: bevy_window::WindowResolution::new(800, 600),
                ..Default::default()
            })
            .id();
        let page = app
            .world_mut()
            .spawn((HostedPage::new(&COUNTER_PAGE), ChildOf(window)))
            .id();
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
}
