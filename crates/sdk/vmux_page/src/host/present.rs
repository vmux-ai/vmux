use bevy_app::{App, Plugin, PostUpdate};
#[cfg(native_host)]
use bevy_ecs::prelude::NonSend;
use bevy_ecs::prelude::{
    Changed, ChildOf, Entity, Has, IntoScheduleConfigs, Populated, Query, Single, With,
};
use bevy_window::{PrimaryWindow, Window};
use vmux_ecs::UiIpcReady;
use vmux_flex::ComputedNode;

#[cfg(native_host)]
use super::native;
use super::{
    BackendMode, HostedPage, PageAppearance, PageBounds, PageHostSet, PageLifecycle, PageRoot,
};
#[cfg(native_host)]
use crate::WebViewDomFlush;

pub(super) struct PageHostPresentPlugin;

impl Plugin for PageHostPresentPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (sync_bounds, render).chain().in_set(PageHostSet::Present),
        );
        #[cfg(native_host)]
        app.add_systems(
            PostUpdate,
            sync_appearance.before(crate::WryWebViewSet::Sync),
        );
        #[cfg(not(native_host))]
        app.add_systems(PostUpdate, sync_appearance.in_set(PageHostSet::Present));
    }
}

fn sync_bounds(
    mut pages: Query<
        (
            Entity,
            Option<&ChildOf>,
            Option<&ComputedNode>,
            Has<PageRoot>,
            &mut PageBounds,
        ),
        (With<HostedPage>, With<UiIpcReady>),
    >,
    windows: Query<(Entity, &Window, Has<PrimaryWindow>)>,
    parents: Query<&ChildOf>,
    mode: Single<&BackendMode>,
    #[cfg(native_host)] mut native_pages: native::NativePages,
) {
    for (entity, child_of, computed, is_root, mut bounds) in &mut pages {
        let next = if let Some(node) =
            computed.filter(|node| !vmux_flex::NodeRect::from(*node).is_empty())
        {
            PageBounds::from(node)
        } else {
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
                    .find_map(|(id, _, is_primary)| is_primary.then_some(id));
            }
            let Some((_, window, _)) = target.and_then(|id| windows.get(id).ok()) else {
                continue;
            };
            PageBounds::from(window)
        };
        if *bounds != next {
            *bounds = next;
            #[cfg(native_host)]
            if mode.0 {
                native_pages.set_page_bounds(entity, next);
            }
            let _ = (entity, &mode);
        }
    }
}

#[cfg(native_host)]
fn sync_appearance(
    mut pages: Populated<
        (&PageAppearance, &mut crate::PageSurfaceAppearance),
        (With<HostedPage>, With<UiIpcReady>, Changed<PageAppearance>),
    >,
    mode: Single<&BackendMode>,
) {
    if !mode.0 {
        return;
    }
    for (appearance, mut surface_appearance) in &mut pages {
        let next = crate::Appearance::from(*appearance);
        if surface_appearance.0 != next {
            surface_appearance.0 = next;
        }
    }
}

#[cfg(not(native_host))]
fn sync_appearance(
    pages: Populated<
        (Entity, &PageAppearance),
        (With<HostedPage>, With<UiIpcReady>, Changed<PageAppearance>),
    >,
    mode: Single<&BackendMode>,
) {
    for (entity, appearance) in &pages {
        let _ = (entity, appearance, &mode);
    }
}

fn render(
    mut lifecycles: Query<&mut PageLifecycle, (With<HostedPage>, With<UiIpcReady>)>,
    mode: Single<&BackendMode>,
    #[cfg(native_host)] views: NonSend<crate::WryWebViews>,
) {
    #[cfg(native_host)]
    if mode.0 {
        for view in views.active.values() {
            let _ = WebViewDomFlush::from(view);
        }
    }
    let _ = &mode;
    for mut lifecycle in &mut lifecycles {
        lifecycle.renders = lifecycle.renders.saturating_add(1);
    }
}
