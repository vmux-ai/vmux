use crate::cef::Browser;
use crate::event::{LayoutOverlayDismissEffect, LayoutOverlayEvent};
use crate::state::LayoutUiState;
use crate::window::VmuxWindow;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
#[cfg(test)]
use bevy_window::Window;
use vmux_cef::prelude::HostWindow;
pub use vmux_contract::layout::{
    LayoutOverlayActive, LayoutOverlayDismissRequest, LayoutOverlayOpened,
};
use vmux_contract::overlay::WindowOverlay;
use vmux_ecs::{UiEvent, UiIpcEventPlugin, UiStateWrite};

pub(crate) struct LayoutOverlayPlugin;

impl Plugin for LayoutOverlayPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<(LayoutOverlayEvent,)>::default())
            .add_message::<LayoutOverlayOpened>()
            .add_observer(emit)
            .add_observer(dismiss)
            .add_systems(PreUpdate, adopt_window_overlays)
            .add_systems(PostUpdate, cleanup);
    }
}

#[derive(Component, Default)]
pub struct LayoutOverlayDismissRevision(pub u64);

fn dismiss(
    trigger: On<LayoutOverlayDismissRequest>,
    mut layouts: Query<&mut LayoutOverlayDismissRevision>,
    mut commands: Commands,
) {
    let layout = trigger.event_target();
    let Ok(mut revision) = layouts.get_mut(layout) else {
        return;
    };
    revision.0 = revision.0.wrapping_add(1).max(1);
    commands.trigger(UiStateWrite::<LayoutUiState>::from_event(
        layout,
        &LayoutOverlayDismissEffect {
            revision: revision.0,
        },
    ));
}

fn emit(
    trigger: On<UiEvent<LayoutOverlayEvent>>,
    mut active: Query<&mut LayoutOverlayActive>,
    mut opened: MessageWriter<LayoutOverlayOpened>,
    mut commands: Commands,
) {
    let webview = trigger.event_target();
    let event = &trigger.event().payload;
    if event.active {
        opened.write(LayoutOverlayOpened { layout: webview });
        if let Ok(mut overlays) = active.get_mut(webview) {
            overlays.0.insert(event.id.clone(), event.kind);
        } else if let Ok(mut entity) = commands.get_entity(webview) {
            entity.insert(LayoutOverlayActive::from((event.id.clone(), event.kind)));
        }
        return;
    }

    let Ok(mut overlays) = active.get_mut(webview) else {
        return;
    };
    overlays.0.remove(&event.id);
}

fn cleanup(active: Populated<(Entity, &LayoutOverlayActive)>, mut commands: Commands) {
    for (entity, overlays) in &active {
        if overlays.0.is_empty() {
            commands.entity(entity).remove::<LayoutOverlayActive>();
        }
    }
}

fn adopt_window_overlays(
    overlays: Populated<
        (Entity, Option<&HostWindow>, Option<&ChildOf>),
        (
            With<WindowOverlay>,
            Without<vmux_contract::FixedWindowOverlay>,
        ),
    >,
    roots: Populated<(Entity, &HostWindow), With<VmuxWindow>>,
    focused_window: crate::window::FocusedWindow,
    mut commands: Commands,
) {
    let Some(window) = focused_window.entity() else {
        return;
    };
    let Some(root) = roots
        .iter()
        .find_map(|(root, host)| (host.0 == window).then_some(root))
    else {
        return;
    };
    for (overlay, host, parent) in &overlays {
        if host.is_some_and(|host| host.0 == window)
            && parent.is_some_and(|parent| parent.parent() == root)
        {
            continue;
        }
        commands.entity(overlay).insert((
            Browser,
            HostWindow(window),
            crate::window::WindowHost(window),
            ChildOf(root),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_systems(PreUpdate, adopt_window_overlays);
        app
    }

    #[test]
    fn an_unparented_overlay_is_placed_in_the_window_root() {
        let mut app = app();
        let window = app
            .world_mut()
            .spawn((Window::default(), vmux_ecs::Active))
            .id();
        let root = app.world_mut().spawn((VmuxWindow, HostWindow(window))).id();
        let overlay = app.world_mut().spawn(WindowOverlay).id();

        app.update();

        let overlay_ref = app.world().entity(overlay);
        assert_eq!(
            overlay_ref.get::<ChildOf>().map(ChildOf::parent),
            Some(root)
        );
        assert!(overlay_ref.contains::<Browser>());
    }

    #[test]
    fn overlay_moves_to_the_focused_window() {
        let mut app = app();
        let old_window = app.world_mut().spawn(Window::default()).id();
        let focused_window = app
            .world_mut()
            .spawn((Window::default(), vmux_ecs::Active))
            .id();
        let elsewhere = app.world_mut().spawn_empty().id();
        let root = app
            .world_mut()
            .spawn((VmuxWindow, HostWindow(focused_window)))
            .id();
        let overlay = app
            .world_mut()
            .spawn((WindowOverlay, HostWindow(old_window), ChildOf(elsewhere)))
            .id();

        app.update();

        let overlay_ref = app.world().entity(overlay);
        assert_eq!(
            overlay_ref.get::<ChildOf>().map(ChildOf::parent),
            Some(root)
        );
        assert_eq!(
            overlay_ref.get::<HostWindow>(),
            Some(&HostWindow(focused_window))
        );
    }

    #[test]
    fn fixed_popup_keeps_its_source_window_when_another_window_is_focused() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            LayoutOverlayPlugin,
        ));
        let source = app.world_mut().spawn(Window::default()).id();
        let focused = app
            .world_mut()
            .spawn((Window::default(), vmux_ecs::Active))
            .id();
        let source_root = app.world_mut().spawn((VmuxWindow, HostWindow(source))).id();
        app.world_mut().spawn((VmuxWindow, HostWindow(focused)));
        let popup = app
            .world_mut()
            .spawn((
                WindowOverlay,
                vmux_contract::FixedWindowOverlay,
                HostWindow(source),
                ChildOf(source_root),
            ))
            .id();
        app.update();
        assert_eq!(
            app.world().get::<HostWindow>(popup),
            Some(&HostWindow(source))
        );
        assert_eq!(
            app.world().get::<ChildOf>(popup).unwrap().parent(),
            source_root
        );
    }

    #[test]
    fn dismiss_request_advances_revision_and_emits_overlay_dismiss_effect() {
        #[derive(Resource, Default)]
        struct DismissRevisions(Vec<u64>);

        fn record(event: On<UiStateWrite<LayoutUiState>>, mut revisions: ResMut<DismissRevisions>) {
            if let Some(effect) = event.update.overlay_dismiss {
                revisions.0.push(effect.revision);
            }
        }

        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            LayoutOverlayPlugin,
        ))
        .init_resource::<DismissRevisions>()
        .add_observer(record);
        let layout = app
            .world_mut()
            .spawn(LayoutOverlayDismissRevision::default())
            .id();
        app.world_mut()
            .trigger(LayoutOverlayDismissRequest { layout });
        app.world_mut()
            .trigger(LayoutOverlayDismissRequest { layout });
        app.world_mut().flush();

        assert_eq!(
            app.world()
                .get::<LayoutOverlayDismissRevision>(layout)
                .unwrap()
                .0,
            2
        );
        assert_eq!(app.world().resource::<DismissRevisions>().0, [1, 2]);
    }
}
