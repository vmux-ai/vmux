#[cfg(native_host)]
use std::any::Any;

#[cfg(native_host)]
use crate::{PageInteractiveState, WebViewDomFlush, WebViewEventDelivered, WryWebViews};
use bevy_app::{App, Plugin};
#[cfg(native_host)]
use bevy_ecs::prelude::NonSend;
use bevy_ecs::prelude::{Add, EntityEvent, On, Query, Remove, Single, With};
#[cfg(native_host)]
use tracing::error;
use vmux_api::UiEventPermissions;
use vmux_api::page::{UiPermissionCheck, UiPermissionQuery};
use vmux_ecs::{
    PageMetadata, UiEmitEvent, UiIpcBlocked, UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision,
    UiIpcReady,
};

use super::components::{
    BackendMode, HostedPage, PageFocusRequest, PageLifecycle, PageScriptRequest,
};

pub(super) struct PageHostInteractionPlugin;

impl Plugin for PageHostInteractionPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(deliver)
            .add_observer(evaluate_script)
            .add_observer(focus)
            .add_observer(block)
            .add_observer(restore);
    }
}

fn deliver(
    trigger: On<UiEmitEvent>,
    mut pages: Query<
        (
            &UiIpcGeneration,
            &UiIpcNavigationRevision,
            &UiIpcEpoch,
            &PageMetadata,
            &mut PageLifecycle,
        ),
        (With<HostedPage>, With<UiIpcReady>),
    >,
    blocked: Query<(), With<UiIpcBlocked>>,
    permissions: Query<&UiEventPermissions>,
    mode: Single<&BackendMode>,
    #[cfg(native_host)] views: NonSend<WryWebViews>,
) {
    let event = trigger.event();
    let entity = event.target;
    if blocked.contains(entity) {
        return;
    }
    let Ok((generation, revision, epoch, metadata, mut lifecycle)) = pages.get_mut(entity) else {
        return;
    };
    if !(event.generation == generation.0
        && event.navigation_revision == revision.0
        && event.ipc_epoch == epoch.0
        && generation.0 != 0
        && revision.0 != 0
        && epoch.0 != 0)
    {
        return;
    }
    if !bool::from(UiPermissionCheck(
        UiPermissionQuery {
            page_url: &metadata.url,
            permission: event.permission,
        },
        permissions.iter(),
    )) {
        return;
    }
    let delivered = {
        #[cfg(native_host)]
        if mode.0 {
            let Some(view) = views.active.get(&entity) else {
                return;
            };
            let ok = match event.payload.typed.as_ref().map(|(typed, _)| typed) {
                Some(typed)
                    if WebViewEventDelivered::from((
                        view,
                        event.id,
                        typed.as_ref() as &dyn Any,
                    ))
                    .0 =>
                {
                    true
                }
                _ => WebViewEventDelivered::from((view, event.id, event.payload.as_ref())).0,
            };
            if ok {
                let _ = WebViewDomFlush::from(view);
            }
            ok
        } else {
            true
        }
        #[cfg(not(native_host))]
        {
            let _ = &mode;
            true
        }
    };
    if delivered {
        lifecycle.host_events = lifecycle.host_events.saturating_add(1);
        event.receipt.mark_delivered();
    }
}

fn evaluate_script(
    trigger: On<PageScriptRequest>,
    mut lifecycles: Query<&mut PageLifecycle, (With<HostedPage>, With<UiIpcReady>)>,
    mode: Single<&BackendMode>,
    #[cfg(native_host)] views: NonSend<WryWebViews>,
) {
    let request = trigger.event();
    let Ok(mut lifecycle) = lifecycles.get_mut(request.page) else {
        return;
    };
    let evaluated = {
        #[cfg(native_host)]
        if mode.0 {
            views.active.get(&request.page).is_some_and(|view| {
                view.raw
                    .evaluate_script(&request.script)
                    .inspect_err(|e| error!("vmux_page: script evaluation failed: {e}"))
                    .is_ok()
            })
        } else {
            true
        }
        #[cfg(not(native_host))]
        {
            let _ = &mode;
            true
        }
    };
    if evaluated {
        lifecycle.scripts_evaluated = lifecycle.scripts_evaluated.saturating_add(1);
    }
}

fn focus(
    trigger: On<PageFocusRequest>,
    pages: Query<(), (With<HostedPage>, With<UiIpcReady>)>,
    mode: Single<&BackendMode>,
    #[cfg(native_host)] views: NonSend<WryWebViews>,
) {
    let entity = trigger.event().page;
    if !pages.contains(entity) {
        return;
    }
    #[cfg(native_host)]
    if mode.0
        && let Some(view) = views.active.get(&entity)
    {
        let _ = view
            .raw
            .focus()
            .inspect_err(|e| error!("vmux_page: focus failed: {e}"));
    }
    let _ = (entity, &mode);
}

fn block(
    trigger: On<Add<UiIpcBlocked>>,
    mut epochs: Query<&mut UiIpcEpoch, With<HostedPage>>,
    #[cfg(native_host)] mut states: Query<&mut PageInteractiveState, With<HostedPage>>,
    mode: Single<&BackendMode>,
) {
    let entity = trigger.event_target();
    let Ok(mut epoch) = epochs.get_mut(entity) else {
        return;
    };
    #[cfg(native_host)]
    if mode.0 {
        if let Ok(mut state) = states.get_mut(entity) {
            *state = PageInteractiveState::from((*state, false));
            epoch.0 = state.ipc_epoch;
        }
        return;
    }
    let _ = &mode;
    epoch.0 = epoch.0.wrapping_add(1).max(1);
}

fn restore(
    trigger: On<Remove<UiIpcBlocked>>,
    mut epochs: Query<&mut UiIpcEpoch, With<HostedPage>>,
    #[cfg(native_host)] mut states: Query<&mut PageInteractiveState, With<HostedPage>>,
    mode: Single<&BackendMode>,
) {
    let entity = trigger.event_target();
    let Ok(mut epoch) = epochs.get_mut(entity) else {
        return;
    };
    #[cfg(native_host)]
    if mode.0 {
        if let Ok(mut state) = states.get_mut(entity) {
            *state = PageInteractiveState::from((*state, true));
            epoch.0 = state.ipc_epoch;
        }
        return;
    }
    let _ = &mode;
    epoch.0 = epoch.0.wrapping_add(1).max(1);
}
