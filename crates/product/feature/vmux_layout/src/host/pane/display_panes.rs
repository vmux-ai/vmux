use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_input::ButtonState;
use bevy_input::keyboard::KeyboardInput;
use bevy_input::prelude::*;
use bevy_window::Window;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached};

use crate::host::command::LayoutRequestSet;
use crate::stack::{ActiveTabParam, LayoutFocus};

use super::Pane;

pub const DISPLAY_PANES_DURATION: Duration = Duration::from_millis(2500);

pub(super) struct DisplayPanesPlugin;

pub(super) struct DisplayPanesTimeout;

impl Plugin for DisplayPanesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<DisplayPanesTimeout>::default(),
            vmux_feature::command::CommandMessagePlugin {
                registrations: &[DisplayPanesRequest::COMMAND_MESSAGE],
            },
        ))
        .add_message::<KeyboardInput>()
        .add_message::<DisplayPanesRequest>()
        .add_message::<SelectPaneIndexRequest>()
        .add_message::<DismissDisplayPanesRequest>()
        .add_message::<crate::SelectRequest>()
        .add_systems(
            Update,
            (open, select_by_index, handle_keyboard, dismiss_or_expire)
                .chain()
                .in_set(LayoutRequestSet::Handle)
                .before(crate::PaneSet::Select),
        )
        .add_observer(on_timeout);
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct DisplayPanesOverlay {
    pub panes: Vec<Entity>,
}

#[vmux_feature::command::command("display_panes")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayPanesRequest;

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectPaneIndexRequest {
    pub index: usize,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DismissDisplayPanesRequest;

fn open(
    mut requests: PopulatedMessageReader<DisplayPanesRequest>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    clock: Res<Clock>,
    existing: Query<Entity, With<DisplayPanesOverlay>>,
    mut commands: Commands,
) {
    requests.clear();
    let Some(tab) = active_tab.get() else {
        return;
    };
    let panes: Vec<Entity> = focus.leaves(tab).into_iter().take(10).collect();
    if panes.is_empty() {
        return;
    }
    for entity in &existing {
        if entity != tab {
            commands
                .entity(entity)
                .remove::<(DisplayPanesOverlay, Deadline<DisplayPanesTimeout>)>();
        }
    }
    commands.entity(tab).insert((
        DisplayPanesOverlay { panes },
        Deadline::<DisplayPanesTimeout>::after(&clock, DISPLAY_PANES_DURATION),
    ));
}

fn select_by_index(
    mut requests: PopulatedMessageReader<SelectPaneIndexRequest>,
    active_tab: ActiveTabParam,
    overlays: Query<(Entity, &DisplayPanesOverlay)>,
    panes: Query<(), With<Pane>>,
    mut selections: MessageWriter<crate::SelectRequest>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Some(tab) = active_tab.get() else {
            continue;
        };
        let Ok((entity, overlay)) = overlays.get(tab) else {
            continue;
        };
        if let Some(&pane) = overlay.panes.get(request.index)
            && panes.contains(pane)
        {
            selections.write(crate::SelectRequest { root: tab, pane });
        }
        commands
            .entity(entity)
            .remove::<(DisplayPanesOverlay, Deadline<DisplayPanesTimeout>)>();
    }
}

#[derive(Clone, Copy)]
struct DisplayPanesKey(KeyCode);

impl DisplayPanesKey {
    fn digit(self) -> Option<usize> {
        match self.0 {
            KeyCode::Digit0 | KeyCode::Numpad0 => Some(0),
            KeyCode::Digit1 | KeyCode::Numpad1 => Some(1),
            KeyCode::Digit2 | KeyCode::Numpad2 => Some(2),
            KeyCode::Digit3 | KeyCode::Numpad3 => Some(3),
            KeyCode::Digit4 | KeyCode::Numpad4 => Some(4),
            KeyCode::Digit5 | KeyCode::Numpad5 => Some(5),
            KeyCode::Digit6 | KeyCode::Numpad6 => Some(6),
            KeyCode::Digit7 | KeyCode::Numpad7 => Some(7),
            KeyCode::Digit8 | KeyCode::Numpad8 => Some(8),
            KeyCode::Digit9 | KeyCode::Numpad9 => Some(9),
            _ => None,
        }
    }

    fn is_modifier(self) -> bool {
        matches!(
            self.0,
            KeyCode::ControlLeft
                | KeyCode::ControlRight
                | KeyCode::ShiftLeft
                | KeyCode::ShiftRight
                | KeyCode::AltLeft
                | KeyCode::AltRight
                | KeyCode::SuperLeft
                | KeyCode::SuperRight
        )
    }
}

fn handle_keyboard(
    mut keys: PopulatedMessageReader<KeyboardInput>,
    active_tab: ActiveTabParam,
    overlays: Query<(Entity, &DisplayPanesOverlay)>,
    panes: Query<(), With<Pane>>,
    mut selections: MessageWriter<crate::SelectRequest>,
    mut commands: Commands,
) {
    let Some(tab) = active_tab.get() else {
        keys.clear();
        return;
    };
    let Ok((entity, overlay)) = overlays.get(tab) else {
        keys.clear();
        return;
    };
    for key in keys.read() {
        let code = DisplayPanesKey(key.key_code);
        if key.state != ButtonState::Pressed || code.is_modifier() {
            continue;
        }
        if let Some(index) = code.digit()
            && let Some(&pane) = overlay.panes.get(index)
            && panes.contains(pane)
        {
            selections.write(crate::SelectRequest { root: tab, pane });
        }
        commands
            .entity(entity)
            .remove::<(DisplayPanesOverlay, Deadline<DisplayPanesTimeout>)>();
        break;
    }
}

fn on_timeout(trigger: On<DeadlineReached<DisplayPanesTimeout>>, mut commands: Commands) {
    commands
        .entity(trigger.entity)
        .remove::<(DisplayPanesOverlay, Deadline<DisplayPanesTimeout>)>();
}

fn dismiss_or_expire(
    mut dismiss: MessageReader<DismissDisplayPanesRequest>,
    active_tab: ActiveTabParam,
    windows: Query<&Window>,
    overlays: Query<Entity, With<DisplayPanesOverlay>>,
    mut commands: Commands,
) {
    let force_dismiss = dismiss.read().count() > 0;
    let current_tab = active_tab.get();
    let lost_focus = !windows.is_empty() && !windows.iter().any(|window| window.focused);
    for entity in &overlays {
        if force_dismiss || lost_focus || current_tab != Some(entity) {
            commands
                .entity(entity)
                .remove::<(DisplayPanesOverlay, Deadline<DisplayPanesTimeout>)>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pane::{PaneBundle, PaneSplitBundle, PaneSplitDirection};
    use crate::space::Space;
    use crate::stack::StackBundle;
    use crate::tab::TabBundle;
    use vmux_ecs::Active;
    use vmux_ecs::LastActivatedAt;
    use vmux_ecs::time::TimePlugin;

    fn test_app() -> (App, Entity, Entity, Entity) {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            TimePlugin,
            crate::LayoutPlugin { runtime: false },
            DisplayPanesPlugin,
        ));
        let space = app.world_mut().spawn((Space, Active)).id();
        let tab = app
            .world_mut()
            .spawn((
                TabBundle::default(),
                Active,
                LastActivatedAt(1),
                ChildOf(space),
            ))
            .id();
        let split = app
            .world_mut()
            .spawn((
                PaneSplitBundle::from(PaneSplitDirection::Row),
                LastActivatedAt(1),
                ChildOf(tab),
            ))
            .id();
        let p0 = app
            .world_mut()
            .spawn((PaneBundle::default(), LastActivatedAt(5), ChildOf(split)))
            .id();
        let p1 = app
            .world_mut()
            .spawn((PaneBundle::default(), LastActivatedAt(1), ChildOf(split)))
            .id();
        app.world_mut()
            .spawn((StackBundle::default(), LastActivatedAt(1), ChildOf(p0)));
        app.world_mut()
            .spawn((StackBundle::default(), LastActivatedAt(1), ChildOf(p1)));
        (app, tab, p0, p1)
    }

    #[test]
    fn display_panes_opens_and_jumps_to_selected_index() {
        let (mut app, tab, p0, p1) = test_app();
        app.world_mut().write_message(DisplayPanesRequest);
        app.update();

        let overlay = app.world().get::<DisplayPanesOverlay>(tab).unwrap();
        assert_eq!(overlay.panes, vec![p0, p1]);

        app.world_mut()
            .write_message(SelectPaneIndexRequest { index: 1 });
        app.update();

        assert!(app.world().get::<DisplayPanesOverlay>(tab).is_none());
        let selected: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<crate::SelectionChanged>>()
            .drain()
            .collect();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].pane, p1);
    }

    #[test]
    fn display_panes_dismisses_on_escape_and_timeout() {
        let (mut app, tab, _, _) = test_app();
        app.world_mut().write_message(DisplayPanesRequest);
        app.update();
        assert!(app.world().get::<DisplayPanesOverlay>(tab).is_some());

        app.world_mut().write_message(DismissDisplayPanesRequest);
        app.update();
        assert!(app.world().get::<DisplayPanesOverlay>(tab).is_none());

        app.world_mut().write_message(DisplayPanesRequest);
        app.update();
        app.world_mut()
            .trigger(DeadlineReached::<DisplayPanesTimeout>::new(tab));
        app.update();
        assert!(app.world().get::<DisplayPanesOverlay>(tab).is_none());
    }
}
