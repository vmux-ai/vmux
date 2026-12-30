use bevy_app::{App, Plugin, PostUpdate, PreUpdate};
use bevy_ecs::prelude::{Changed, Entity, IntoScheduleConfigs, NonSend, Query};
use tracing::error;

use crate::platform::{PlatformWebViewPlugin, WebViewAppearance};
use crate::webview::dom::{CancelledReads, DomInteractionEpoch};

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
        app.init_resource::<vmux_ecs::AsyncRuntime>()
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
            .add_plugins(PlatformWebViewPlugin);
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
            let _ = WebViewAppearance::from((
                PlatformWebView(&handle.raw),
                appearance.0,
                route.transparent,
            ));
        }
        if let Some(replacement) = views.replacements.get(&entity)
            && replacement.mirror.appearance.get() != appearance.0
        {
            replacement.mirror.appearance.set(appearance.0);
            let _ = WebViewAppearance::from((
                PlatformWebView(&replacement.raw),
                appearance.0,
                replacement.mirror.page.get().transparent,
            ));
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
                let _ = CancelledReads::from(&handle.dom);
            }
            handle.mirror.ipc_epoch.set(state.ipc_epoch);
            let _ = DomInteractionEpoch::from((&handle.dom, previous_epoch));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::webview::Appearance;

    #[test]
    fn interactive_state_advances_epoch_only_on_blocked_transition_and_rearms_sync() {
        let initial = PageInteractiveState::from((true, 1));
        assert!(!initial.blocked);
        assert_eq!(initial.ipc_epoch, 1);
        assert!(!initial.sync_pending);

        let blocked = PageInteractiveState::from((initial, false));
        assert!(blocked.blocked);
        assert_eq!(blocked.ipc_epoch, 2);
        assert!(blocked.sync_pending);
        assert!(!blocked.sync_attempted);

        let repeated = PageInteractiveState::from((blocked, false));
        assert!(repeated.blocked);
        assert_eq!(repeated.ipc_epoch, 2);
        assert!(repeated.sync_pending);
        assert!(!repeated.sync_attempted);

        let restored = PageInteractiveState::from((repeated, true));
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
                PageInteractiveState::from((true, 1)),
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
