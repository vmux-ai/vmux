use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::{Commands, NonSendMarker};
use bevy_window::Window;
use vmux_ecs::CascadeRemovePlugin;

use crate::platform::{Host, LayoutPlatform};

pub(super) struct WindowButtonsPlugin;

impl Plugin for WindowButtonsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CascadeRemovePlugin::<Window, WindowButtonsApplied>::default())
            .add_message::<WindowButtonsEffect>()
            .add_systems(
                PostUpdate,
                (
                    project_visibility,
                    apply_visibility.after(project_visibility),
                ),
            );
    }
}

#[derive(Component)]
struct WindowButtonsApplied {
    visible: bool,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct WindowButtonsEffect {
    window: Entity,
    visible: bool,
}

fn project_visibility(
    headers: Query<(Entity, Has<crate::Open>), With<crate::Header>>,
    hierarchy: crate::window::WindowHierarchy,
    windows: Populated<
        (
            Entity,
            Ref<Window>,
            Option<&crate::zen_peek::ZenPeek>,
            Option<&WindowButtonsApplied>,
        ),
        Without<vmux_ecs::TuiWindow>,
    >,
    mut effects: MessageWriter<WindowButtonsEffect>,
) {
    for (entity, window, peek, applied) in &windows {
        let mut visible = peek.is_some_and(|p| p.header);
        if !visible {
            for (header, open) in &headers {
                if open && hierarchy.get(header) == Some(entity) {
                    visible = true;
                    break;
                }
            }
        }
        if !window.is_added() && applied.is_some_and(|applied| applied.visible == visible) {
            continue;
        }
        effects.write(WindowButtonsEffect {
            window: entity,
            visible,
        });
    }
}

fn apply_visibility(
    mut effects: PopulatedMessageReader<WindowButtonsEffect>,
    windows: Query<(), With<Window>>,
    mut commands: Commands,
    _non_send: NonSendMarker,
) {
    for effect in effects.read() {
        if windows.contains(effect.window)
            && Host::set_window_buttons_visible(effect.window, effect.visible)
        {
            commands.entity(effect.window).insert(WindowButtonsApplied {
                visible: effect.visible,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::{MessageCursor, Messages};
    use vmux_cef::prelude::HostWindow;

    struct Windows {
        app: App,
        cursor: MessageCursor<WindowButtonsEffect>,
    }

    impl Windows {
        fn new() -> Self {
            let mut app = App::new();
            app.add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                WindowButtonsPlugin,
            ));
            Self {
                app,
                cursor: MessageCursor::default(),
            }
        }

        fn window(&mut self) -> Entity {
            self.app.world_mut().spawn(Window::default()).id()
        }

        fn header(&mut self, window: Entity) -> Entity {
            let root = self
                .app
                .world_mut()
                .spawn((HostWindow(window), crate::window::WindowHost(window)))
                .id();
            self.app
                .world_mut()
                .spawn((crate::Header, crate::Open, ChildOf(root)))
                .id()
        }

        fn update(&mut self) -> Vec<WindowButtonsEffect> {
            self.app.update();
            self.cursor
                .read(self.app.world().resource::<Messages<WindowButtonsEffect>>())
                .copied()
                .collect()
        }

        fn acknowledge(&mut self, effects: &[WindowButtonsEffect]) {
            for effect in effects {
                self.app
                    .world_mut()
                    .entity_mut(effect.window)
                    .insert(WindowButtonsApplied {
                        visible: effect.visible,
                    });
            }
        }
    }

    #[test]
    fn only_the_window_with_an_open_header_shows_buttons() {
        let mut windows = Windows::new();
        let first = windows.window();
        let second = windows.window();
        let header = windows.header(first);
        let effects = windows.update();
        assert_eq!(effects.len(), 2);
        assert!(effects.contains(&WindowButtonsEffect {
            window: first,
            visible: true
        }));
        assert!(effects.contains(&WindowButtonsEffect {
            window: second,
            visible: false
        }));
        windows.acknowledge(&effects);
        assert!(windows.update().is_empty());
        windows
            .app
            .world_mut()
            .entity_mut(header)
            .remove::<crate::Open>();
        assert_eq!(
            windows.update(),
            vec![WindowButtonsEffect {
                window: first,
                visible: false
            }]
        );
    }

    #[test]
    fn unavailable_native_window_retries_until_acknowledged() {
        let mut windows = Windows::new();
        let window = windows.window();
        windows.header(window);
        let effects = windows.update();
        assert_eq!(
            effects,
            vec![WindowButtonsEffect {
                window,
                visible: true
            }]
        );
        assert_eq!(windows.update(), effects);
        windows.acknowledge(&effects);
        assert!(windows.update().is_empty());
    }

    #[test]
    fn removing_and_reattaching_window_reapplies_unchanged_visibility() {
        let mut windows = Windows::new();
        let window = windows.window();
        windows.header(window);
        let effects = windows.update();
        windows.acknowledge(&effects);
        assert!(windows.update().is_empty());
        windows
            .app
            .world_mut()
            .entity_mut(window)
            .remove::<Window>();
        windows
            .app
            .world_mut()
            .entity_mut(window)
            .insert(Window::default());
        assert_eq!(windows.update(), effects);
    }

    #[test]
    fn reparenting_header_updates_both_windows() {
        let mut windows = Windows::new();
        let first = windows.window();
        let second = windows.window();
        let header = windows.header(first);
        let effects = windows.update();
        windows.acknowledge(&effects);
        let root = windows
            .app
            .world_mut()
            .spawn((HostWindow(second), crate::window::WindowHost(second)))
            .id();
        windows
            .app
            .world_mut()
            .entity_mut(header)
            .insert(ChildOf(root));
        let effects = windows.update();
        assert_eq!(effects.len(), 2);
        assert!(effects.contains(&WindowButtonsEffect {
            window: first,
            visible: false
        }));
        assert!(effects.contains(&WindowButtonsEffect {
            window: second,
            visible: true
        }));
    }

    #[test]
    fn removed_window_stops_effects_without_retaining_its_receipt() {
        let mut windows = Windows::new();
        let window = windows.window();
        windows.header(window);
        let effects = windows.update();
        windows.acknowledge(&effects);
        windows
            .app
            .world_mut()
            .entity_mut(window)
            .remove::<Window>();
        assert!(windows.update().is_empty());
        assert!(
            windows
                .app
                .world()
                .get::<WindowButtonsApplied>(window)
                .is_none()
        );
        windows.app.world_mut().entity_mut(window).despawn();
        assert!(windows.update().is_empty());
    }
}
