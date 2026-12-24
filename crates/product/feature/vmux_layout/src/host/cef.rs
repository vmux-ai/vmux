use bevy::prelude::Changed;
use bevy::prelude::*;
use bevy_cef::prelude::*;
use vmux_api::PageIcon;
use vmux_api::VmuxRoute;
use vmux_ecs::launcher::RendersLauncherPanel;
use vmux_ecs::page::{HostsPage, PagePlacementCatalog};
use vmux_ecs::{PageMetadata, Url};
use vmux_flex::prelude::*;

#[derive(Component)]
#[require(ZoomLevel)]
pub struct Browser;

#[derive(Component)]
#[require(
    crate::LayoutUiStateUpdates,
    ReloadRevision,
    crate::overlay::LayoutOverlayDismissRevision,
    vmux_ecs::UiState<vmux_api::annotation::AnnotationUiState>,
    vmux_page::LayoutOverlaySlots
)]
pub struct LayoutCef;

impl LayoutCef {
    fn metadata() -> PageMetadata {
        PageMetadata {
            title: "vmux".to_string(),
            url: "vmux://layout/".to_string(),
            ..Default::default()
        }
    }

    pub fn bundle(host_window: Entity) -> impl Bundle {
        (
            Self,
            HostsPage,
            RendersLauncherPanel,
            Self::metadata(),
            HostWindow(host_window),
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                ..default()
            },
            Transform::default(),
            Visibility::Visible,
        )
    }
}

#[derive(Component, Default)]
pub struct ReloadRevision(pub u64);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct Loading;

#[derive(Component, Clone, Debug, Reflect, Default)]
#[reflect(Component)]
pub struct NavigationState {
    pub can_go_back: bool,
    pub can_go_forward: bool,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayoutCefStateSet {
    Apply,
    Mirror,
}

pub struct LayoutCefPlugin;

impl Plugin for LayoutCefPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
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
    cef_q: Query<&PageMetadata, (Without<Url>, Changed<PageMetadata>)>,
    mut urls: Query<&mut PageMetadata, With<Url>>,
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
    pages: PagePlacementCatalog,
) {
    while let Ok(ev) = cef_rx.0.try_recv() {
        let Ok(mut meta) = browser_meta.get_mut(ev.webview) else {
            continue;
        };
        let reports_title = pages.reports_title(&meta.url);
        CefMetadataUpdate { reports_title }.apply(&mut meta, ev);
    }
}

#[derive(Clone, Copy)]
struct CefMetadataUpdate {
    reports_title: bool,
}

impl CefMetadataUpdate {
    fn apply(self, meta: &mut PageMetadata, ev: bevy_cef::core::prelude::WebviewCefStateEvent) {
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

impl Browser {
    pub fn new(url: &str) -> impl Bundle {
        (
            Self,
            WebviewWindowed,
            WebviewWindowedNativeFocus,
            WebviewOpaqueWindowedBackground,
            PageMetadata {
                title: url.to_string(),
                url: url.to_string(),
                icon: PageIcon::None,
                bg_color: None,
            },
            WebviewSource::new(url),
            ResolvedWebviewUri(url.to_string()),
            WebviewSize(Vec2::new(1280.0, 720.0)),
            Transform::default(),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                ..default()
            },
            Visibility::Visible,
        )
    }

    pub fn new_with_title(url: &str, title: &str) -> impl Bundle {
        (
            Self,
            WebviewWindowed,
            WebviewWindowedNativeFocus,
            WebviewOpaqueWindowedBackground,
            PageMetadata {
                title: title.to_string(),
                url: url.to_string(),
                icon: PageIcon::None,
                bg_color: None,
            },
            WebviewSource::new(url),
            ResolvedWebviewUri(url.to_string()),
            WebviewSize(Vec2::new(1280.0, 720.0)),
            Transform::default(),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                ..default()
            },
            Visibility::Visible,
        )
    }

    pub fn hosted_page(url: &str, title: &str) -> impl Bundle {
        Self::hosted_page_with_icon(url, title, PageIcon::None)
    }

    pub fn hosted_page_with_icon(url: &str, title: &str, icon: PageIcon) -> impl Bundle {
        (
            Self,
            crate::hosted_page::Surface::new(url),
            WebviewWindowed,
            WebviewOpaqueWindowedBackground,
            HostsPage,
            PageMetadata {
                title: title.to_string(),
                url: url.to_string(),
                icon,
                bg_color: None,
            },
            WebviewSize(Vec2::new(1280.0, 720.0)),
            Transform::default(),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                ..default()
            },
            Visibility::Visible,
        )
    }
}

#[cfg(test)]
mod tests;
