use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::entity::EntityHashSet;
use bevy_ecs::prelude::*;
use bevy_log::prelude::*;
use bevy_winit::{EventLoopProxy, EventLoopProxyWrapper, WinitUserEvent};
use vmux_api::UiEventPermissions;
use vmux_api::page::{UiPermissionCheck, UiPermissionQuery};
use vmux_cef::core::prelude::{BinIpcEpoch, BinIpcNavigationRevision, BinIpcSurfaceGeneration};
use vmux_cef::prelude::{BinHostEmitEvent, RequestReload, RequestReloadIgnoreCache, ZoomLevel};
use vmux_contract::layout::surface::{Loading, SurfaceBlocked, WarmPageSpare};
use vmux_contract::overlay::PopupDismissRequest;
use vmux_contract::{ResolvedColorScheme, ResolvedScheme};
use vmux_ecs::channel::ChannelSender;
use vmux_ecs::page::PageReady;
use vmux_ecs::time::Clock;
use vmux_job::worker::{WorkerPool, WorkerTask};
use vmux_page::{
    Appearance, PageSurfaceAppearance, PlatformWebView, WebViewDomFlush, WebViewEventDelivered,
    WebViewFocus, WebViewReload, WryWebView, WryWebViewSet, WryWebViews,
};

use super::MacosUpdateSet;
use super::embedder::{PageRenderDirty, PageRenderDirtyReceiver, PageRenderDirtySender};
use super::native_focus::{
    FocusAttempt, FocusSet, HostedSurface, ResponderCompleted, ResponderRequested,
};
use super::page_lifecycle::ClosePageDropdownsRequested;
use super::presentation::NativeFinalizeSet;
use crate::command::StopLoadingRequested;

const CLOSE_PAGE_DROPDOWNS: &str = "for (const popup of document.querySelectorAll('[data-vmux-dropdown-popup]:popover-open')) popup.hidePopover();";

pub(super) struct PageRendererPlugin;

impl Plugin for PageRendererPlugin {
    fn build(&self, app: &mut App) {
        let (dirty_tx, dirty_rx) = ChannelSender::unbounded();
        app.init_non_send::<PageRenderer>()
            .insert_resource(PageRenderDirtySender {
                sender: dirty_tx,
                wake_pending: Arc::new(AtomicBool::new(false)),
            })
            .insert_resource(PageRenderDirtyReceiver(dirty_rx.0))
            .add_message::<PageRenderDirty>()
            .add_systems(First, accept_wakes)
            .add_systems(Update, dismiss_popups)
            .add_systems(
                Update,
                (sync_appearance, sync_scale)
                    .chain()
                    .in_set(MacosUpdateSet::Appearance),
            )
            .add_systems(
                PostUpdate,
                (drain_dirty_renders, render, collect_retired)
                    .chain()
                    .after(NativeFinalizeSet)
                    .after(WryWebViewSet::Sync),
            )
            .add_systems(PostUpdate, focus.in_set(FocusSet::Apply))
            .add_observer(close_dropdowns)
            .add_observer(stop_loading)
            .add_observer(forward_host_emit)
            .add_observer(reload)
            .add_observer(hard_reload);
    }
}

pub(crate) struct PageRenderer {
    pub(super) retired: Vec<RetiredPage>,
    retirement_wake_pending: Arc<AtomicBool>,
    retirement_wake_task: Option<WorkerTask<()>>,
    retirement_wake_pool: WorkerPool,
}

impl Default for PageRenderer {
    fn default() -> Self {
        Self {
            retired: Vec::new(),
            retirement_wake_pending: Arc::new(AtomicBool::new(false)),
            retirement_wake_task: None,
            retirement_wake_pool: WorkerPool::from(("vmux-retired-wake", 1, 8)),
        }
    }
}

pub(super) struct RetiredPage {
    _surface: WryWebView,
    expires_at: Instant,
}

impl RetiredPage {
    const LIFETIME: Duration = Duration::from_millis(500);
}

impl From<(WryWebView, Instant)> for RetiredPage {
    fn from((surface, now): (WryWebView, Instant)) -> Self {
        let _ = surface
            .raw
            .set_visible(false)
            .inspect_err(|e| error!("vmux_page: set_visible failed: {e}"));
        Self {
            _surface: surface,
            expires_at: now + Self::LIFETIME,
        }
    }
}

fn collect_retired(
    mut renderer: NonSendMut<PageRenderer>,
    clock: Option<Res<Clock>>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    renderer.retired.retain(|surface| surface.expires_at > now);
    let _ = renderer
        .retirement_wake_task
        .take_if(|task| bool::from(&*task));
    let (Some(proxy), Some(deadline)) = (
        proxy.as_deref(),
        renderer
            .retired
            .iter()
            .map(|surface| surface.expires_at)
            .min(),
    ) else {
        return;
    };
    if renderer
        .retirement_wake_pending
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let delay = deadline.saturating_duration_since(now);
    let pending = renderer.retirement_wake_pending.clone();
    let proxy: EventLoopProxy<WinitUserEvent> = (**proxy).clone();
    match WorkerTask::try_from((
        &renderer.retirement_wake_pool,
        None,
        move |cancel| {
            thread::sleep(delay);
            pending.store(false, Ordering::Release);
            if !bool::from(&cancel) {
                let _ = proxy.send_event(WinitUserEvent::WakeUp);
            }
        },
        true,
    )) {
        Ok(task) => renderer.retirement_wake_task = Some(task),
        Err(_) => renderer
            .retirement_wake_pending
            .store(false, Ordering::Release),
    }
}

fn accept_wakes(dirty: Res<PageRenderDirtySender>) {
    dirty.wake_pending.store(false, Ordering::Release);
}

fn reload(
    event: On<RequestReload>,
    surfaces: Query<&HostedSurface>,
    views: NonSend<WryWebViews>,
    mut commands: Commands,
) {
    let Ok(hosted) = surfaces.get(event.webview) else {
        return;
    };
    if let Some(surface) = views.active.get(&event.webview)
        && surface
            .raw
            .reload()
            .inspect_err(|e| error!("vmux_page: reload failed for {}: {e}", hosted.page.url))
            .is_ok()
    {
        commands
            .entity(event.webview)
            .try_insert(Loading)
            .try_remove::<PageReady>();
    }
}

fn hard_reload(
    event: On<RequestReloadIgnoreCache>,
    surfaces: Query<(), With<HostedSurface>>,
    views: NonSend<WryWebViews>,
    mut commands: Commands,
) {
    if !surfaces.contains(event.webview) {
        return;
    }
    if let Some(surface) = views.active.get(&event.webview)
        && WebViewReload::from(PlatformWebView(&surface.raw)).0
    {
        commands
            .entity(event.webview)
            .try_insert(Loading)
            .try_remove::<PageReady>();
    }
}

fn dismiss_popups(
    mut requests: PopulatedMessageReader<PopupDismissRequest>,
    views: NonSend<WryWebViews>,
) {
    requests.clear();
    for surface in views.active.values() {
        let _ = surface
            .raw
            .evaluate_script("window.dispatchEvent(new Event('vmux-deactivated'));")
            .inspect_err(|e| error!("vmux_page: script evaluation failed: {e}"));
    }
}

fn close_dropdowns(request: On<ClosePageDropdownsRequested>, views: NonSend<WryWebViews>) {
    if let Some(surface) = views.active.get(&request.surface) {
        let _ = surface
            .raw
            .evaluate_script(CLOSE_PAGE_DROPDOWNS)
            .inspect_err(|e| error!("vmux_page: script evaluation failed: {e}"));
    }
}

fn stop_loading(
    request: On<StopLoadingRequested>,
    views: NonSend<WryWebViews>,
    mut commands: Commands,
) {
    if let Some(surface) = views.active.get(&request.event().webview) {
        let _ = surface
            .raw
            .evaluate_script("window.stop();")
            .inspect_err(|e| error!("vmux_page: script evaluation failed: {e}"));
        commands.entity(request.event().webview).remove::<Loading>();
    }
}

fn drain_dirty_renders(
    receiver: Res<PageRenderDirtyReceiver>,
    mut dirty: MessageWriter<PageRenderDirty>,
) {
    let mut seen = EntityHashSet::default();
    while let Some(entity) = receiver.0.try_recv() {
        if seen.insert(entity) {
            dirty.write(PageRenderDirty(entity));
        }
    }
}

fn render(
    mut dirty: PopulatedMessageReader<PageRenderDirty>,
    If(views): If<NonSend<WryWebViews>>,
    ready_spares: Query<(), (With<WarmPageSpare>, With<PageReady>)>,
) {
    for event in dirty.read() {
        let Some(surface) = views.active.get(&event.0) else {
            continue;
        };
        if ready_spares.contains(event.0) {
            continue;
        }
        let _ = WebViewDomFlush::from(surface);
    }
}

fn focus(
    mut requested: PopulatedMessageReader<ResponderRequested>,
    attempts: Query<&FocusAttempt>,
    views: Option<NonSend<WryWebViews>>,
    mut completed: MessageWriter<ResponderCompleted>,
) {
    for request in requested.read() {
        let accepted = match (attempts.get(request.attempt), views.as_deref()) {
            (Ok(attempt), Some(views)) => match views.active.get(&attempt.surface) {
                Some(surface) => WebViewFocus::from(PlatformWebView(&surface.raw)).0,
                None => false,
            },
            _ => false,
        };
        completed.write(ResponderCompleted {
            attempt: request.attempt,
            accepted,
        });
    }
}

fn forward_host_emit(
    host_emit: On<BinHostEmitEvent>,
    If(views): If<NonSend<WryWebViews>>,
    hosted: Query<&HostedSurface>,
    authority: Query<(
        &BinIpcSurfaceGeneration,
        &BinIpcNavigationRevision,
        &BinIpcEpoch,
    )>,
    permissions: Query<&UiEventPermissions>,
    blocked: Query<(), With<SurfaceBlocked>>,
) {
    let Ok(page) = hosted.get(host_emit.webview) else {
        return;
    };
    let Some(surface) = views.active.get(&host_emit.webview) else {
        return;
    };
    let Ok((surface_generation, navigation_revision, ipc_epoch)) = authority.get(host_emit.webview)
    else {
        return;
    };
    if *host_emit.event() != (surface_generation.0, navigation_revision.0, ipc_epoch.0) {
        return;
    }
    if blocked.contains(host_emit.webview) {
        return;
    }
    if !bool::from(UiPermissionCheck(
        UiPermissionQuery {
            page_url: page.page.url,
            permission: host_emit.permission,
        },
        permissions.iter(),
    )) {
        warn!(
            "blocked binary host event {} for unexpected page URL {}",
            host_emit.id, page.page.url
        );
        return;
    }
    let delivered = match Option::<&(dyn Any + Send + Sync)>::from(host_emit.event()) {
        Some(typed)
            if WebViewEventDelivered::from((surface, host_emit.id, typed as &dyn Any)).0 =>
        {
            true
        }
        _ => WebViewEventDelivered::from((surface, host_emit.id, host_emit.as_ref())).0,
    };
    if delivered {
        let () = host_emit.event().into();
    }
}

fn sync_appearance(
    mut surfaces: Query<&mut PageSurfaceAppearance>,
    appearance: Single<Ref<ResolvedColorScheme>>,
) {
    if !appearance.is_changed() {
        return;
    }
    let next = match appearance.0 {
        ResolvedScheme::Light => Appearance::Light,
        ResolvedScheme::Dark => Appearance::Dark,
    };
    info!("browser_platform: colour scheme set to {next:?}");
    for mut surface in &mut surfaces {
        if surface.0 != next {
            surface.0 = next;
        }
    }
}

fn sync_scale(
    If(views): If<NonSend<WryWebViews>>,
    zoom: Populated<(Entity, &ZoomLevel), Changed<ZoomLevel>>,
) {
    for (entity, level) in zoom.iter() {
        let scale = 1.2f64.powf(level.0);
        if let Some(surface) = views.active.get(&entity) {
            let _ = surface
                .raw
                .zoom(scale)
                .inspect_err(|e| error!("vmux_page: zoom failed: {e}"));
        }
        if let Some(surface) = views.replacements.get(&entity) {
            let _ = surface
                .raw
                .zoom(scale)
                .inspect_err(|e| error!("vmux_page: zoom failed: {e}"));
        }
    }
}
