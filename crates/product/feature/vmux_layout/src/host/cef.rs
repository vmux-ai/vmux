use std::mem;

use bevy_app::prelude::*;
use bevy_ecs::prelude::Changed;
use bevy_ecs::prelude::*;
use bevy_transform::prelude::*;
use vmux_api::PageIcon;
use vmux_api::VmuxRoute;
use vmux_cef::core::prelude::WebviewCefStateEvent;
use vmux_cef::prelude::*;
use vmux_contract::Url;
use vmux_contract::launcher::RendersLauncherPanel;
pub use vmux_contract::layout::surface::{
    Browser, HostedPageBundle, HostedSurface, LayoutCef, Loading, NavigationState, ReloadRevision,
};
use vmux_contract::layout::window::WindowHost;
use vmux_ecs::PageMetadata;
use vmux_ecs::page::{HostsPage, PageManifest, PagePlacement};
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

impl From<Entity> for LayoutCefBundle {
    fn from(host_window: Entity) -> Self {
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
                ..Default::default()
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
                if tab_meta.icon != PageIcon::None {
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
        let current = mem::take(&mut *meta);
        *meta = CefMetadataUpdate::from((reports_title, current, ev)).0;
    }
}

struct CefMetadataUpdate(PageMetadata);

impl From<(bool, PageMetadata, WebviewCefStateEvent)> for CefMetadataUpdate {
    fn from((reports_title, mut meta, ev): (bool, PageMetadata, WebviewCefStateEvent)) -> Self {
        let on_native_view = VmuxRoute::parse(&meta.url).is_some();
        let navigating_away = ev
            .url
            .as_deref()
            .is_some_and(|url| VmuxRoute::parse(url).is_none());
        if on_native_view && !navigating_away {
            if reports_title && let Some(title) = ev.title {
                meta.title = title;
            }
            return Self(meta);
        }
        if let Some(url) = ev.url {
            meta.url = url;
            meta.icon = PageIcon::None;
        }
        if let Some(title) = ev.title {
            meta.title = title;
        }
        if let Some(favicon) = ev.favicon_url {
            meta.icon = PageIcon::from(favicon);
        }
        Self(meta)
    }
}

#[cfg(test)]
mod tests;
