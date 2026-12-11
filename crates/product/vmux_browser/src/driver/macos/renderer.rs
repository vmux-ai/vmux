use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};

use bevy::prelude::*;
use bevy::winit::{EventLoopProxy, EventLoopProxyWrapper, WinitUserEvent};
use bevy_cef::core::prelude::{BinIpcEpoch, BinIpcNavigationRevision, BinIpcSurfaceGeneration};
use bevy_cef::prelude::{BinHostEmitEvent, RequestReload, RequestReloadIgnoreCache, ZoomLevel};
use vmux_api::UiEventPermissions;
use vmux_ecs::page::PageReady;
use vmux_job::blocking::BlockingPool;
use vmux_page::{Appearance, WebView};
use vmux_setting::{ResolvedColorScheme, ResolvedScheme};

use super::MacosUpdateSet;
use super::embedder::PAGE_RENDER_DIRTY;
use crate::native_focus::{
    FocusAttempt, FocusSet, HostedSurface, ResponderCompleted, ResponderRequested,
};

const CLOSE_PAGE_DROPDOWNS: &str = "for (const popup of document.querySelectorAll('[data-vmux-dropdown-popup]:popover-open')) popup.hidePopover();";

static RETIREMENT_WAKE_POOL: LazyLock<BlockingPool> =
    LazyLock::new(|| BlockingPool::new("vmux-retired-wake", 1, 8));

pub(super) struct PageRendererPlugin;

impl Plugin for PageRendererPlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<PageRenderer>()
            .add_systems(Update, dismiss_popups)
            .add_systems(
                Update,
                (sync_appearance, sync_scale)
                    .chain()
                    .in_set(MacosUpdateSet::Appearance),
            )
            .add_systems(
                PostUpdate,
                render.after(vmux_layout::presentation::NativePresentationSet::Finalize),
            )
            .add_systems(PostUpdate, focus.in_set(FocusSet::Apply))
            .add_observer(close_dropdowns)
            .add_observer(stop_loading)
            .add_observer(forward_host_emit)
            .add_observer(reload)
            .add_observer(hard_reload);
    }
}

pub(super) struct PageRenderer {
    pub(super) active: HashMap<Entity, WebView>,
    pub(super) replacements: HashMap<Entity, WebView>,
    retired: Vec<RetiredPage>,
    retirement_wake_pending: Arc<AtomicBool>,
}

impl Default for PageRenderer {
    fn default() -> Self {
        Self {
            active: HashMap::new(),
            replacements: HashMap::new(),
            retired: Vec::new(),
            retirement_wake_pending: Arc::new(AtomicBool::new(false)),
        }
    }
}

struct RetiredPage {
    _surface: WebView,
    expires_at: std::time::Instant,
}

impl RetiredPage {
    const LIFETIME: std::time::Duration = std::time::Duration::from_millis(500);

    fn new(surface: WebView, now: std::time::Instant) -> Self {
        surface.set_visible(false);
        Self {
            _surface: surface,
            expires_at: now + Self::LIFETIME,
        }
    }
}

impl PageRenderer {
    pub(super) fn appearance(scheme: ResolvedScheme) -> Appearance {
        match scheme {
            ResolvedScheme::Light => Appearance::Light,
            ResolvedScheme::Dark => Appearance::Dark,
        }
    }
}

pub(super) struct PageRendererDriver;

impl PageRendererDriver {
    pub(super) fn retire_page(
        renderer: &mut PageRenderer,
        entity: Entity,
        now: std::time::Instant,
        proxy: Option<&EventLoopProxyWrapper>,
    ) -> bool {
        let mut retired = false;
        if let Some(surface) = renderer.replacements.remove(&entity) {
            Self::hold_retired(renderer, surface, now);
            retired = true;
        }
        if let Some(surface) = renderer.active.remove(&entity) {
            Self::hold_retired(renderer, surface, now);
            retired = true;
        }
        if retired {
            Self::schedule_retirement_wake(renderer, now, proxy);
        }
        retired
    }

    pub(super) fn install_page(
        renderer: &mut PageRenderer,
        entity: Entity,
        surface: WebView,
        now: std::time::Instant,
        proxy: Option<&EventLoopProxyWrapper>,
    ) {
        let Some(current) = renderer.active.insert(entity, surface) else {
            return;
        };
        current.set_interactive(false);
        if let std::collections::hash_map::Entry::Vacant(e) = renderer.replacements.entry(entity) {
            e.insert(current);
        } else {
            Self::hold_retired(renderer, current, now);
            Self::schedule_retirement_wake(renderer, now, proxy);
        }
    }

    pub(super) fn commit_replacement(
        renderer: &mut PageRenderer,
        entity: Entity,
        now: std::time::Instant,
        proxy: Option<&EventLoopProxyWrapper>,
    ) {
        let Some(surface) = renderer.replacements.remove(&entity) else {
            return;
        };
        Self::hold_retired(renderer, surface, now);
        Self::schedule_retirement_wake(renderer, now, proxy);
    }

    fn hold_retired(renderer: &mut PageRenderer, surface: WebView, now: std::time::Instant) {
        renderer.retired.push(RetiredPage::new(surface, now));
    }

    pub(super) fn collect_retired(
        renderer: &mut PageRenderer,
        now: std::time::Instant,
        proxy: Option<&EventLoopProxyWrapper>,
    ) {
        renderer.retired.retain(|surface| surface.expires_at > now);
        Self::schedule_retirement_wake(renderer, now, proxy);
    }

    fn schedule_retirement_wake(
        renderer: &PageRenderer,
        now: std::time::Instant,
        proxy: Option<&EventLoopProxyWrapper>,
    ) {
        let Some(proxy) = proxy else {
            return;
        };
        let Some(deadline) = renderer
            .retired
            .iter()
            .map(|surface| surface.expires_at)
            .min()
        else {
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
        let fallback_pending = renderer.retirement_wake_pending.clone();
        let proxy: EventLoopProxy<WinitUserEvent> = (**proxy).clone();
        if let Some(task) = RETIREMENT_WAKE_POOL.spawn(None, move || {
            std::thread::sleep(delay);
            pending.store(false, Ordering::Release);
            let _ = proxy.send_event(WinitUserEvent::WakeUp);
        }) {
            std::mem::forget(task);
        } else {
            fallback_pending.store(false, Ordering::Release);
        }
    }
}

fn reload(
    event: On<RequestReload>,
    surfaces: Query<(), With<HostedSurface>>,
    renderer: NonSend<PageRenderer>,
    mut commands: Commands,
) {
    if !surfaces.contains(event.webview) {
        return;
    }
    if let Some(surface) = renderer.active.get(&event.webview)
        && surface.reload()
    {
        commands
            .entity(event.webview)
            .try_insert(vmux_layout::Loading)
            .try_remove::<PageReady>();
    }
}

fn hard_reload(
    event: On<RequestReloadIgnoreCache>,
    surfaces: Query<(), With<HostedSurface>>,
    renderer: NonSend<PageRenderer>,
    mut commands: Commands,
) {
    if !surfaces.contains(event.webview) {
        return;
    }
    if let Some(surface) = renderer.active.get(&event.webview)
        && surface.reload_ignore_cache()
    {
        commands
            .entity(event.webview)
            .try_insert(vmux_layout::Loading)
            .try_remove::<PageReady>();
    }
}

fn dismiss_popups(
    mut requests: MessageReader<vmux_ecs::overlay::PopupDismissRequest>,
    renderer: NonSend<PageRenderer>,
) {
    if requests.read().count() == 0 {
        return;
    }
    for surface in renderer.active.values() {
        surface.evaluate_script("window.dispatchEvent(new Event('vmux-deactivated'));");
    }
}

fn close_dropdowns(
    request: On<crate::page_lifecycle::ClosePageDropdownsRequested>,
    renderer: NonSend<PageRenderer>,
) {
    if let Some(surface) = renderer.active.get(&request.surface) {
        surface.evaluate_script(CLOSE_PAGE_DROPDOWNS);
    }
}

fn stop_loading(
    request: On<crate::command::StopLoadingRequested>,
    renderer: NonSend<PageRenderer>,
    mut commands: Commands,
) {
    if let Some(surface) = renderer.active.get(&request.event().webview) {
        surface.evaluate_script("window.stop();");
        commands
            .entity(request.event().webview)
            .remove::<vmux_layout::Loading>();
    }
}

fn render(
    renderer: Option<NonSend<PageRenderer>>,
    ready_spares: Query<(), (With<vmux_layout::warm_page::WarmPageSpare>, With<PageReady>)>,
) {
    let Some(renderer) = renderer else {
        return;
    };
    let mut dirty = Vec::new();
    {
        let mut pending = PAGE_RENDER_DIRTY
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        dirty.extend(pending.drain());
    }
    for entity in dirty.drain(..) {
        let Some(surface) = renderer.active.get(&entity) else {
            continue;
        };
        surface.sync_interactive_state();
        if ready_spares.contains(entity) {
            continue;
        }
        surface.render();
    }
}

fn focus(
    mut requested: MessageReader<ResponderRequested>,
    attempts: Query<&FocusAttempt>,
    renderer: Option<NonSend<PageRenderer>>,
    mut completed: MessageWriter<ResponderCompleted>,
) {
    for request in requested.read() {
        let accepted = match (attempts.get(request.attempt), renderer.as_deref()) {
            (Ok(attempt), Some(renderer)) => match renderer.active.get(&attempt.surface) {
                Some(surface) => surface.take_first_responder(),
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
    renderer: Option<NonSend<PageRenderer>>,
    hosted: Query<&HostedSurface>,
    authority: Query<(
        &BinIpcSurfaceGeneration,
        &BinIpcNavigationRevision,
        &BinIpcEpoch,
    )>,
    permissions: Query<&UiEventPermissions>,
    blocked: Query<(), With<vmux_layout::hosted_page::SurfaceBlocked>>,
) {
    let Some(renderer) = renderer else {
        return;
    };
    let Ok(page) = hosted.get(host_emit.webview()) else {
        return;
    };
    let Some(surface) = renderer.active.get(&host_emit.webview()) else {
        return;
    };
    let Ok((surface_generation, navigation_revision, ipc_epoch)) =
        authority.get(host_emit.webview())
    else {
        return;
    };
    if !host_emit.matches_authority(surface_generation.0, navigation_revision.0, ipc_epoch.0) {
        return;
    }
    if blocked.contains(host_emit.webview()) {
        return;
    }
    if !vmux_api::page::UiPermissionCheck::allows_page(
        permissions.iter(),
        page.page.url,
        host_emit.permission(),
    ) {
        warn!(
            "blocked binary host event {} for unexpected page URL {}",
            host_emit.id(),
            page.page.url
        );
        return;
    }
    let delivered = match host_emit.typed_payload() {
        Some(typed) if surface.deliver_typed(host_emit.id(), typed) => true,
        _ => surface.deliver(host_emit.id(), host_emit.payload()),
    };
    if delivered {
        host_emit.mark_delivered();
    }
}

fn sync_appearance(
    renderer: Option<NonSend<PageRenderer>>,
    appearance: Single<Ref<ResolvedColorScheme>>,
) {
    if !appearance.is_changed() {
        return;
    }
    let Some(renderer) = renderer else {
        return;
    };
    let appearance = PageRenderer::appearance(appearance.0);
    info!("browser_platform: colour scheme set to {appearance:?}");
    for surface in renderer.active.values() {
        surface.set_appearance(appearance);
    }
    for surface in renderer.replacements.values() {
        surface.set_appearance(appearance);
    }
}

fn sync_scale(
    renderer: Option<NonSend<PageRenderer>>,
    zoom: Query<(Entity, &ZoomLevel), Changed<ZoomLevel>>,
) {
    let Some(renderer) = renderer else {
        return;
    };
    for (entity, level) in zoom.iter() {
        let scale = 1.2f64.powf(level.0);
        if let Some(surface) = renderer.active.get(&entity) {
            surface.set_page_scale(scale);
        }
        if let Some(surface) = renderer.replacements.get(&entity) {
            surface.set_page_scale(scale);
        }
    }
}
