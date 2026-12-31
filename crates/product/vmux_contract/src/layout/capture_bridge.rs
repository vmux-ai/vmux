use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_window::Window;
use vmux_ecs::input::{CaptureFocus, CloseViewRequest, KeyCaptureSet};
use vmux_ecs::{CollectionView, DomainSet, JobWake, PageOpenSet, UiPageReady};

use crate::PageOpenTask;
use crate::layout::space::{Space, SpaceHierarchy};
use crate::layout::stack::{CloseStackReason, CloseStackRequest, FocusedStack};
use crate::layout::window::WindowHierarchy;
use crate::workspace::ComputeFocusSet;

const SHORTCUTS_URL: &str = "vmux://shortcuts/";

pub struct ViewCaptureBridgePlugin;

impl Plugin for ViewCaptureBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CloseViewRequest>()
            .add_message::<CloseStackRequest>()
            .add_observer(sync_collection_view_ready)
            .add_systems(
                Update,
                (
                    sync_capture_focus
                        .after(ComputeFocusSet)
                        .before(KeyCaptureSet),
                    forward_close_view.after(DomainSet::Domain),
                    sync_collection_view_to_space,
                    normalize_shortcuts_alias
                        .after(PageOpenSet::ResolveTarget)
                        .before(PageOpenSet::HandleKnownPages),
                ),
            );
    }
}

fn sync_capture_focus(
    mut views: Populated<(Entity, &ChildOf, &mut CaptureFocus)>,
    hierarchy: WindowHierarchy,
    windows: Query<&Window>,
    focus: FocusedStack,
) {
    for (webview, parent, mut capture) in &mut views {
        let focused = focus.stack == Some(parent.parent())
            && hierarchy
                .get(webview)
                .and_then(|window| windows.get(window).ok())
                .is_some_and(|window| window.visible && window.focused);
        if capture.focused != focused {
            capture.focused = focused;
        }
    }
}

fn forward_close_view(
    mut requests: PopulatedMessageReader<CloseViewRequest>,
    parents: Query<&ChildOf, With<CaptureFocus>>,
    mut close_requests: MessageWriter<CloseStackRequest>,
    wake: Option<Res<JobWake>>,
) {
    for request in requests.read() {
        let Ok(parent) = parents.get(request.target) else {
            continue;
        };
        close_requests.write(CloseStackRequest {
            stack: parent.parent(),
            reason: CloseStackReason::ByUser,
        });
        if let Some(wake) = wake.as_deref() {
            wake.0.wake_by_ref();
        }
    }
}

fn sync_collection_view_ready(
    trigger: On<UiPageReady>,
    mut views: Query<&mut CollectionView, With<CaptureFocus>>,
    hierarchy: SpaceHierarchy,
    spaces: Query<&CollectionView, (With<Space>, Without<CaptureFocus>)>,
) {
    let webview = trigger.event().page;
    let Ok(mut view) = views.get_mut(webview) else {
        return;
    };
    let next = hierarchy
        .get(webview)
        .and_then(|space| spaces.get(space).ok())
        .copied()
        .unwrap_or_default();
    view.set_if_neq(next);
}

fn sync_collection_view_to_space(
    views: Populated<(Entity, &CollectionView), (With<CaptureFocus>, Changed<CollectionView>)>,
    hierarchy: SpaceHierarchy,
    mut spaces: Query<&mut CollectionView, (With<Space>, Without<CaptureFocus>)>,
) {
    for (webview, view) in &views {
        if let Some(space) = hierarchy.get(webview)
            && let Ok(mut current) = spaces.get_mut(space)
        {
            current.set_if_neq(*view);
        }
    }
}

fn normalize_shortcuts_alias(mut tasks: Populated<&mut PageOpenTask, Changed<PageOpenTask>>) {
    let canonical_trimmed = SHORTCUTS_URL.trim_end_matches('/');
    for mut task in &mut tasks {
        let url = task.url.trim().trim_end_matches('/');
        if url == canonical_trimmed || matches!(url, "vmux://cheatsheet" | "vmux://cheetsheet") {
            task.url = SHORTCUTS_URL.to_string();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::stack::{ActiveStack, LocalActiveStackBundle};
    use crate::layout::window::WindowHost;
    use bevy_ecs::message::Messages;

    #[test]
    fn focused_view_updates_capture_focus_and_forwards_close_view_to_stack() {
        let mut app = App::new();
        app.add_plugins(ViewCaptureBridgePlugin);
        let window = app
            .world_mut()
            .spawn(Window {
                focused: true,
                visible: true,
                ..Default::default()
            })
            .id();
        let root = app.world_mut().spawn(WindowHost(window)).id();
        let stack = app.world_mut().spawn(ChildOf(root)).id();
        let view = app
            .world_mut()
            .spawn((CaptureFocus::default(), ChildOf(stack)))
            .id();
        app.world_mut()
            .spawn(LocalActiveStackBundle::from(ActiveStack {
                stack: Some(stack),
                ..Default::default()
            }));

        app.update();
        assert!(app.world().get::<CaptureFocus>(view).unwrap().focused);

        app.world_mut()
            .write_message(CloseViewRequest { target: view });
        app.update();
        let closes = app
            .world_mut()
            .resource_mut::<Messages<CloseStackRequest>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(closes.len(), 1);
        assert_eq!(closes[0].stack, stack);

        app.world_mut().get_mut::<Window>(window).unwrap().focused = false;
        app.update();
        assert!(!app.world().get::<CaptureFocus>(view).unwrap().focused);
    }
}
