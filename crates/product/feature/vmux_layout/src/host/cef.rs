use bevy::prelude::Changed;
use bevy::prelude::*;
use vmux_api::PageIcon;
use vmux_api::VmuxRoute;
use vmux_cef::core::prelude::WebviewCefStateEvent;
use vmux_cef::prelude::*;
use vmux_ecs::launcher::RendersLauncherPanel;
pub use vmux_ecs::layout::surface::{
    Browser, HostedPageBundle, HostedSurface, LayoutCef, Loading, NavigationState, ReloadRevision,
};
use vmux_ecs::layout::window::WindowHost;
use vmux_ecs::page::{HostsPage, PageManifest, PagePlacement};
use vmux_ecs::{PageMetadata, Url};
use vmux_flex::prelude::*;

#[derive(Bundle)]
pub struct LayoutCefBundle {
    pub cef: LayoutCef,
    pub hosts_page: HostsPage,
    pub renders_launcher: RendersLauncherPanel,
    pub metadata: PageMetadata,
    pub host_window: HostWindow,
    pub window_host: WindowHost,
    pub ui_state: crate::LayoutUiStateUpdates,
    pub reload_revision: ReloadRevision,
    pub dismiss_revision: crate::overlay::LayoutOverlayDismissRevision,
    pub annotation_ui_state: vmux_ecs::UiState<vmux_api::annotation::AnnotationUiState>,
    pub overlay_slots: vmux_page::LayoutOverlaySlots,
    pub node: Node,
    pub transform: Transform,
    pub visibility: Visibility,
}

impl LayoutCefBundle {
    pub fn new(host_window: Entity) -> Self {
        Self {
            cef: LayoutCef,
            hosts_page: HostsPage,
            renders_launcher: RendersLauncherPanel,
            metadata: PageMetadata {
                title: "vmux".to_string(),
                url: "vmux://layout/".to_string(),
                ..Default::default()
            },
            host_window: HostWindow(host_window),
            window_host: WindowHost(host_window),
            ui_state: crate::LayoutUiStateUpdates::default(),
            reload_revision: ReloadRevision::default(),
            dismiss_revision: crate::overlay::LayoutOverlayDismissRevision::default(),
            annotation_ui_state: vmux_ecs::UiState::default(),
            overlay_slots: vmux_page::LayoutOverlaySlots::default(),
            node: Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                ..default()
            },
            transform: Transform::default(),
            visibility: Visibility::Visible,
        }
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayoutCefStateSet {
    Apply,
    Mirror,
}

pub struct LayoutCefPlugin;

impl Plugin for LayoutCefPlugin {
    fn build(&self, app: &mut App) {
        app.register_required_components::<Browser, ZoomLevel>()
            .register_required_components::<LayoutCef, crate::LayoutUiStateUpdates>()
            .register_required_components::<LayoutCef, ReloadRevision>()
            .register_required_components::<LayoutCef, crate::overlay::LayoutOverlayDismissRevision>()
            .register_required_components::<
                LayoutCef,
                vmux_ecs::UiState<vmux_api::annotation::AnnotationUiState>,
            >()
            .register_required_components::<LayoutCef, vmux_page::LayoutOverlaySlots>()
            .configure_sets(
            Update,
            (
                vmux_ecs::LayoutSet::CefStateApply,
                vmux_ecs::LayoutSet::CefStateMirror,
            )
                .chain(),
        )
        .configure_sets(
            Update,
            (
                LayoutCefStateSet::Apply.in_set(vmux_ecs::LayoutSet::CefStateApply),
                LayoutCefStateSet::Mirror.in_set(vmux_ecs::LayoutSet::CefStateMirror),
            ),
        )
        .add_systems(
            Update,
            apply_state_from_webview.in_set(LayoutCefStateSet::Apply),
        )
        .add_systems(
            Update,
            mirror_metadata_to_url.in_set(LayoutCefStateSet::Mirror),
        );
    }
}

fn mirror_metadata_to_url(
    cef_q: Populated<&PageMetadata, (Without<Url>, Changed<PageMetadata>)>,
    mut urls: Populated<&mut PageMetadata, With<Url>>,
) {
    for tab_meta in cef_q.iter() {
        if tab_meta.url.is_empty() {
            continue;
        }
        for mut url_meta in urls.iter_mut() {
            if url_meta.url == tab_meta.url {
                if !tab_meta.title.is_empty() {
                    url_meta.title.clone_from(&tab_meta.title);
                }
                if !tab_meta.icon.is_none() {
                    url_meta.icon.clone_from(&tab_meta.icon);
                }
                if tab_meta.bg_color.is_some() {
                    url_meta.bg_color.clone_from(&tab_meta.bg_color);
                }
                break;
            }
        }
    }
}

fn apply_state_from_webview(
    cef_rx: Res<WebviewCefStateReceiver>,
    mut browser_meta: Query<&mut PageMetadata>,
    manifests: Query<&PageManifest>,
) {
    while let Some(ev) = cef_rx.0.try_recv() {
        let Ok(mut meta) = browser_meta.get_mut(ev.webview) else {
            continue;
        };
        let reports_title = PagePlacement::reports_title(manifests.iter(), &meta.url);
        CefMetadataUpdate { reports_title }.apply(&mut meta, ev);
    }
}

#[derive(Clone, Copy)]
struct CefMetadataUpdate {
    reports_title: bool,
}

impl CefMetadataUpdate {
    fn apply(self, meta: &mut PageMetadata, ev: WebviewCefStateEvent) {
        let route = VmuxRoute::parse(&meta.url);
        let on_native_view = route.is_some();
        let navigating_away = ev
            .url
            .as_deref()
            .is_some_and(|url| VmuxRoute::parse(url).is_none());
        if on_native_view && !navigating_away {
            if self.reports_title
                && let Some(title) = ev.title
            {
                meta.title = title;
            }
            return;
        }
        if let Some(url) = ev.url {
            meta.url = url;
            meta.icon = PageIcon::None;
        }
        if let Some(title) = ev.title {
            meta.title = title;
        }
        if let Some(favicon) = ev.favicon_url {
            meta.icon = PageIcon::favicon(favicon);
        }
    }
}

#[derive(Bundle)]
pub struct BrowserBundle {
    pub browser: Browser,
    pub windowed: WebviewWindowed,
    pub native_focus: WebviewWindowedNativeFocus,
    pub opaque_background: WebviewOpaqueWindowedBackground,
    pub metadata: PageMetadata,
    pub source: WebviewSource,
    pub resolved_uri: ResolvedWebviewUri,
    pub size: WebviewSize,
    pub transform: Transform,
    pub node: Node,
    pub visibility: Visibility,
}

impl BrowserBundle {
    pub fn new(url: &str) -> Self {
        Self::with_title(url, url)
    }

    pub fn with_title(url: &str, title: &str) -> Self {
        Self {
            browser: Browser,
            windowed: WebviewWindowed,
            native_focus: WebviewWindowedNativeFocus,
            opaque_background: WebviewOpaqueWindowedBackground,
            metadata: PageMetadata {
                title: title.to_string(),
                url: url.to_string(),
                icon: PageIcon::None,
                bg_color: None,
            },
            source: WebviewSource::from(url),
            resolved_uri: ResolvedWebviewUri(url.to_string()),
            size: WebviewSize(Vec2::new(1280.0, 720.0)),
            transform: Transform::default(),
            node: Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                ..default()
            },
            visibility: Visibility::Visible,
        }
    }
}

#[cfg(test)]
mod tests;
