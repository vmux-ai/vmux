use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_transform::prelude::Transform;
use bevy_window::Window;
use vmux_cef::prelude::{
    Browsers, HostWindow, WebviewNativeOverlay, WebviewSet, WebviewWindowed, can_emit_to,
    execute_js, set_windowed_focus,
};
use vmux_contract::overlay::WindowOverlay;
use vmux_contract::workspace::{ComputeFocusSet, StackCommandSet, TabCommandSet};
use vmux_ecs::{CommandSet, UiIpcReady};
use vmux_flex::prelude::*;
use vmux_layout::{OverlayOpen, OverlaySet};
use vmux_manifest::command::{
    CommandBar, CommandBarEmitReady, CommandBarFocusRequested, CommandBarNativeOverlay,
    CommandBarPanelFocused, CommandBarSet, CommandBarWindowed, HostsLauncher, OverlayShownInline,
    PendingCommandBarReveal, RendersLauncherPanel,
};

const FOCUS_INPUT_JS: &str = "const input = document.getElementById('command-bar-input'); if (input) { input.focus({ preventScroll: true }); }";

pub(super) struct CommandBarSurfacePlugin;

impl Plugin for CommandBarSurfacePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(attach_added)
            .add_observer(focus)
            .configure_sets(
                Update,
                CommandBarSet::Prewarm.before(WebviewSet::CreateAndResize),
            )
            .configure_sets(
                Update,
                (CommandBarSet::ReadIntents, CommandBarSet::Open)
                    .after(TabCommandSet)
                    .after(StackCommandSet),
            )
            .configure_sets(Update, CommandBarSet::Dismiss.before(ComputeFocusSet))
            .configure_sets(
                PostUpdate,
                CommandBarSet::Reveal.after(LayoutSystems::Layout),
            )
            .add_systems(First, sync_emit_ready)
            .add_systems(
                PreUpdate,
                (attach_missing, sync_capabilities, sync_emit_ready).chain(),
            )
            .add_systems(
                Update,
                (sync_capabilities, sync_emit_ready)
                    .chain()
                    .before(CommandBarSet::Prewarm)
                    .before(CommandSet::WriteBarSnapshots),
            )
            .add_systems(Update, sync_presentation.after(OverlaySet::AfterApply))
            .add_systems(PostUpdate, sync_presentation.after(CommandBarSet::Reveal));
    }
}

fn attach_added(
    trigger: On<Add<CommandBar>>,
    existing: Query<(), With<WindowOverlay>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    if existing.contains(entity) {
        return;
    }
    commands.entity(entity).insert((
        WindowOverlay,
        Node {
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(0.0),
            display: Display::None,
            ..Default::default()
        },
        Transform::default(),
        Visibility::Hidden,
    ));
}

fn attach_missing(
    bars: Populated<Entity, (With<CommandBar>, Without<WindowOverlay>)>,
    mut commands: Commands,
) {
    for entity in &bars {
        commands.entity(entity).insert((
            WindowOverlay,
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                display: Display::None,
                ..Default::default()
            },
            Transform::default(),
            Visibility::Hidden,
        ));
    }
}

fn focus(trigger: On<CommandBarFocusRequested>, browsers: Option<NonSend<Browsers>>) {
    let Some(browsers) = browsers.as_deref() else {
        return;
    };
    let target = trigger.event().target;
    set_windowed_focus(browsers, &target, true);
    execute_js(browsers, &target, FOCUS_INPUT_JS);
}

fn sync_capabilities(
    bars: Query<
        (
            Entity,
            Has<WebviewNativeOverlay>,
            Has<CommandBarNativeOverlay>,
            Has<WebviewWindowed>,
            Has<CommandBarWindowed>,
        ),
        With<CommandBar>,
    >,
    panels: Query<
        (Entity, Option<&HostWindow>, Has<CommandBarPanelFocused>),
        With<RendersLauncherPanel>,
    >,
    windows: Query<&Window>,
    mut commands: Commands,
) {
    for (entity, native_overlay, marked_overlay, windowed, marked_windowed) in &bars {
        if native_overlay != marked_overlay {
            if native_overlay {
                commands.entity(entity).insert(CommandBarNativeOverlay);
            } else {
                commands.entity(entity).remove::<CommandBarNativeOverlay>();
            }
        }
        if windowed != marked_windowed {
            if windowed {
                commands.entity(entity).insert(CommandBarWindowed);
            } else {
                commands.entity(entity).remove::<CommandBarWindowed>();
            }
        }
    }
    for (entity, host, marked_focused) in &panels {
        let focused =
            host.is_some_and(|host| windows.get(host.0).is_ok_and(|window| window.focused));
        if focused != marked_focused {
            if focused {
                commands.entity(entity).insert(CommandBarPanelFocused);
            } else {
                commands.entity(entity).remove::<CommandBarPanelFocused>();
            }
        }
    }
}

fn sync_emit_ready(
    browsers: Option<NonSend<Browsers>>,
    surfaces: Query<
        (Entity, Has<CommandBarEmitReady>),
        Or<(
            With<CommandBar>,
            With<RendersLauncherPanel>,
            With<HostsLauncher>,
            With<UiIpcReady>,
        )>,
    >,
    mut commands: Commands,
) {
    let Some(browsers) = browsers.as_deref() else {
        return;
    };
    for (entity, marked_ready) in &surfaces {
        let ready = can_emit_to(browsers, &entity);
        if ready != marked_ready {
            if ready {
                commands.entity(entity).insert(CommandBarEmitReady);
            } else {
                commands.entity(entity).remove::<CommandBarEmitReady>();
            }
        }
    }
}

fn sync_presentation(
    mut bars: Populated<
        (
            &mut Node,
            &mut Visibility,
            &OverlayOpen,
            Has<PendingCommandBarReveal>,
            Has<OverlayShownInline>,
            Has<WebviewNativeOverlay>,
        ),
        With<CommandBar>,
    >,
) {
    for (mut node, mut visibility, overlay_open, pending_reveal, inline, native_overlay) in
        &mut bars
    {
        let (target_display, target_visibility) = if native_overlay {
            (Display::Flex, Visibility::Visible)
        } else if inline {
            (Display::None, Visibility::Hidden)
        } else if overlay_open.0 && !pending_reveal {
            (Display::Flex, Visibility::Visible)
        } else if pending_reveal {
            (Display::Flex, Visibility::Hidden)
        } else {
            (Display::None, Visibility::Hidden)
        };
        if node.display != target_display {
            node.display = target_display;
        }
        if *visibility != target_visibility {
            *visibility = target_visibility;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::command_bar::OpenId;
    use vmux_layout::{Overlay, OverlayPlugin};

    #[test]
    fn command_bar_entity_gains_window_overlay_and_tracks_overlay_visibility() {
        let mut app = App::new();
        app.add_plugins((OverlayPlugin, CommandBarSurfacePlugin));
        let bar = app
            .world_mut()
            .spawn((CommandBar, Overlay, OverlayOpen(false)))
            .id();
        app.update();

        assert!(app.world().get::<WindowOverlay>(bar).is_some());
        assert_eq!(app.world().get::<Node>(bar).unwrap().display, Display::None);
        assert_eq!(
            *app.world().get::<Visibility>(bar).unwrap(),
            Visibility::Hidden
        );

        app.world_mut()
            .entity_mut(bar)
            .insert(PendingCommandBarReveal {
                frames: 0,
                open_id: OpenId::NONE,
                payload: None,
                started_at: None,
                last_retry: None,
            });
        app.update();
        assert_eq!(app.world().get::<Node>(bar).unwrap().display, Display::Flex);
        assert_eq!(
            *app.world().get::<Visibility>(bar).unwrap(),
            Visibility::Hidden
        );

        app.world_mut()
            .entity_mut(bar)
            .remove::<PendingCommandBarReveal>()
            .insert(OverlayOpen(true));
        app.update();
        assert_eq!(app.world().get::<Node>(bar).unwrap().display, Display::Flex);
        assert_eq!(
            *app.world().get::<Visibility>(bar).unwrap(),
            Visibility::Visible
        );

        app.world_mut().entity_mut(bar).insert(OverlayShownInline);
        app.update();
        assert_eq!(app.world().get::<Node>(bar).unwrap().display, Display::None);
        assert_eq!(
            *app.world().get::<Visibility>(bar).unwrap(),
            Visibility::Hidden
        );
    }

    #[test]
    fn capabilities_sync_panel_focus_and_native_surface_markers() {
        let mut app = App::new();
        app.add_plugins((OverlayPlugin, CommandBarSurfacePlugin));
        let focused_window = app
            .world_mut()
            .spawn(Window {
                focused: true,
                ..Default::default()
            })
            .id();
        let panel = app
            .world_mut()
            .spawn((RendersLauncherPanel, HostWindow(focused_window)))
            .id();
        let bar = app
            .world_mut()
            .spawn((
                CommandBar,
                Overlay,
                OverlayOpen(false),
                WebviewWindowed,
                WebviewNativeOverlay,
            ))
            .id();
        app.update();

        assert!(app.world().get::<CommandBarPanelFocused>(panel).is_some());
        assert!(app.world().get::<CommandBarWindowed>(bar).is_some());
        assert!(app.world().get::<CommandBarNativeOverlay>(bar).is_some());
        assert_eq!(
            *app.world().get::<Visibility>(bar).unwrap(),
            Visibility::Visible
        );
    }
}
