use bevy_app::{App, Plugin, PostUpdate, PreUpdate};
use bevy_ecs::prelude::{Changed, Entity, IntoScheduleConfigs, NonSend, Query};
use bevy_ecs::system::NonSendMarker;
use tracing::error;

use crate::platform::{Host, PagePlatform};

use super::{
    PageInteractiveState, PageNavigationCommitted, PageRouteState, PageSurfaceAppearance,
    PlatformWebView, WebViewLoadEvent, WryWebViews,
};

#[vmux_macro::system_set]
pub enum WryWebViewSet {
    Drain,
    Sync,
    Render,
}

pub struct WryWebViewPlugin;

impl Plugin for WryWebViewPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<vmux_task::TokioRuntime>()
            .init_non_send::<WryWebViews>()
            .configure_sets(PreUpdate, WryWebViewSet::Drain)
            .configure_sets(
                PostUpdate,
                (
                    WryWebViewSet::Drain,
                    WryWebViewSet::Sync,
                    WryWebViewSet::Render,
                )
                    .chain(),
            )
            .add_systems(PreUpdate, drain_load_events.in_set(WryWebViewSet::Drain))
            .add_systems(PostUpdate, drain_load_events.in_set(WryWebViewSet::Drain))
            .add_systems(
                PostUpdate,
                (sync_appearance, sync_interactive)
                    .chain()
                    .in_set(WryWebViewSet::Sync),
            )
            .add_systems(
                PostUpdate,
                pump_platform_events.in_set(WryWebViewSet::Render),
            );
    }
}

fn drain_load_events(
    views: NonSend<WryWebViews>,
    mut states: Query<(
        Entity,
        &mut PageNavigationCommitted,
        &mut PageInteractiveState,
    )>,
) {
    for (entity, mut committed, mut interactive) in &mut states {
        let Some(handle) = views.active.get(&entity) else {
            continue;
        };
        let mut events = handle.load_events.borrow_mut();
        for event in events.drain(..) {
            match event {
                WebViewLoadEvent::NavigationCommitted => {
                    committed.0 = true;
                }
                WebViewLoadEvent::DocumentFinished => {
                    interactive.sync_pending = true;
                    interactive.sync_attempted = false;
                }
            }
        }
    }
}

fn sync_appearance(
    views: NonSend<WryWebViews>,
    surfaces: Query<
        (Entity, &PageSurfaceAppearance, &PageRouteState),
        Changed<PageSurfaceAppearance>,
    >,
) {
    for (entity, appearance, route) in &surfaces {
        if let Some(handle) = views.active.get(&entity)
            && handle.mirror.appearance.get() != appearance.0
        {
            handle.mirror.appearance.set(appearance.0);
            PlatformWebView(&handle.raw).set_appearance(appearance.0, route.transparent);
        }
        if let Some(replacement) = views.replacements.get(&entity)
            && replacement.mirror.appearance.get() != appearance.0
        {
            replacement.mirror.appearance.set(appearance.0);
            PlatformWebView(&replacement.raw)
                .set_appearance(appearance.0, replacement.mirror.page.get().transparent);
        }
    }
}

fn sync_interactive(
    views: NonSend<WryWebViews>,
    mut states: Query<(Entity, &mut PageInteractiveState)>,
) {
    for (entity, mut state) in &mut states {
        let Some(handle) = views.active.get(&entity) else {
            continue;
        };
        let previous_blocked = handle.mirror.blocked.get();
        let previous_epoch = handle.mirror.ipc_epoch.get();
        if previous_blocked != state.blocked || previous_epoch != state.ipc_epoch {
            handle.mirror.blocked.set(state.blocked);
            if state.blocked && !previous_blocked {
                handle.dom.cancel_pending_reads();
            }
            handle.mirror.ipc_epoch.set(state.ipc_epoch);
            handle.dom.interaction_epoch_changed(previous_epoch);
        }
        if !state.sync_pending || state.sync_attempted {
            continue;
        }
        state.sync_attempted = true;
        let inert = if state.blocked { "true" } else { "false" };
        let script = format!(
            "(()=>{{globalThis.__vmuxIpcEpoch={};const apply=()=>{{if({inert}&&document.activeElement instanceof HTMLElement)document.activeElement.blur();if(document.body)document.body.inert={inert};}};if(document.body)apply();else document.addEventListener('DOMContentLoaded',apply,{{once:true}});}})();",
            state.ipc_epoch
        );
        if let Err(error) = handle.raw.evaluate_script(&script) {
            error!("vmux_page: script evaluation failed: {error}");
            state.sync_attempted = false;
            handle.waker.wake_by_ref();
        } else {
            state.sync_pending = false;
        }
    }
}

fn pump_platform_events(_: NonSendMarker) {
    Host::pump_webview_events();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::webview::Appearance;

    #[test]
    fn interactive_state_advances_epoch_only_on_blocked_transition_and_rearms_sync() {
        let initial = PageInteractiveState::new(true, 1);
        assert!(!initial.blocked);
        assert_eq!(initial.ipc_epoch, 1);
        assert!(!initial.sync_pending);

        let blocked = initial.with_interactive(false);
        assert!(blocked.blocked);
        assert_eq!(blocked.ipc_epoch, 2);
        assert!(blocked.sync_pending);
        assert!(!blocked.sync_attempted);

        let repeated = blocked.with_interactive(false);
        assert!(repeated.blocked);
        assert_eq!(repeated.ipc_epoch, 2);
        assert!(repeated.sync_pending);
        assert!(!repeated.sync_attempted);

        let restored = repeated.with_interactive(true);
        assert!(!restored.blocked);
        assert_eq!(restored.ipc_epoch, 3);
        assert!(restored.sync_pending);
        assert!(!restored.sync_attempted);
    }

    #[test]
    fn plugin_initializes_views_and_runs_schedules_without_conflicts() {
        let mut app = App::new();
        app.add_plugins(WryWebViewPlugin);
        let entity = app
            .world_mut()
            .spawn((
                PageSurfaceAppearance(Appearance::Dark),
                PageInteractiveState::new(true, 1),
                PageNavigationCommitted(false),
            ))
            .id();
        app.update();

        assert!(app.world().contains_non_send::<WryWebViews>());
        assert!(
            !app.world()
                .get::<PageNavigationCommitted>(entity)
                .unwrap()
                .0
        );
    }
}
