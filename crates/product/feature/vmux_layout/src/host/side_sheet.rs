use super::Open;
use crate::platform::{Host, LayoutPlatform};
#[cfg(test)]
use crate::settings::LayoutSettings;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_reflect::prelude::*;
pub use vmux_contract::layout::SideSheet;
use vmux_contract::store::WorkspaceStoredPlugin;
pub use vmux_ecs::layout::space::SideSheetSectionsExpanded;
use vmux_flex::prelude::*;

impl Plugin for SideSheetLayoutPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(WorkspaceStoredPlugin::<SideSheetSectionsExpanded>::default())
            .register_type::<SideSheetPaneExpanded>()
            .add_observer(on_open_added)
            .add_observer(on_open_removed);
        if Host::supports_window_buttons() {
            app.add_plugins(super::window_buttons::WindowButtonsPlugin);
        }
    }
}

pub(crate) struct SideSheetLayoutPlugin;

#[derive(Component, Reflect, Default, Clone, Copy, Debug, PartialEq, Eq)]
#[component(storage = "SparseSet")]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::side_sheet"]
#[require(moonshine_save::prelude::Save)]
pub struct SideSheetPaneExpanded;

#[derive(Component, PartialEq, Eq)]
pub enum SideSheetPosition {
    Left,
    Right,
    Bottom,
}

fn on_open_added(
    trigger: On<Add<Open>>,
    mut side_sheet_q: Query<(&SideSheetPosition, &mut Visibility, &mut Node), With<SideSheet>>,
) {
    if let Ok((pos, mut visibility, mut node)) = side_sheet_q.get_mut(trigger.event_target())
        && *pos == SideSheetPosition::Left
    {
        *visibility = Visibility::Visible;
        node.display = Display::Flex;
    }
}

fn on_open_removed(
    trigger: On<Remove<Open>>,
    mut side_sheet_q: Query<(&SideSheetPosition, &mut Visibility, &mut Node), With<SideSheet>>,
) {
    if let Ok((pos, mut visibility, mut node)) = side_sheet_q.get_mut(trigger.event_target())
        && *pos == SideSheetPosition::Left
    {
        *visibility = Visibility::Hidden;
        node.display = Display::None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visibility_changes_only_for_the_side_sheet_whose_open_state_changed() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_observer(on_open_added)
            .add_observer(on_open_removed);
        app.world_mut().spawn(LayoutSettings::default());
        let first = app
            .world_mut()
            .spawn((
                SideSheet,
                SideSheetPosition::Left,
                Open,
                Visibility::Hidden,
                Node {
                    display: Display::None,
                    ..Default::default()
                },
            ))
            .id();
        let second = app
            .world_mut()
            .spawn((
                SideSheet,
                SideSheetPosition::Left,
                Visibility::Hidden,
                Node {
                    display: Display::None,
                    ..Default::default()
                },
            ))
            .id();

        app.update();

        assert_eq!(
            app.world().get::<Visibility>(first),
            Some(&Visibility::Visible)
        );
        assert_eq!(
            app.world().get::<Visibility>(second),
            Some(&Visibility::Hidden)
        );

        app.world_mut().entity_mut(first).remove::<Open>();
        app.world_mut().entity_mut(second).insert(Open);
        app.update();

        assert_eq!(
            app.world().get::<Visibility>(first),
            Some(&Visibility::Hidden)
        );
        assert_eq!(
            app.world().get::<Visibility>(second),
            Some(&Visibility::Visible)
        );
    }
}
