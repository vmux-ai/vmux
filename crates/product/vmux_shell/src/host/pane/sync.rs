use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
pub use vmux_contract::layout::pane::SynchronizePanes;
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_manifest::command::CommandMessagePlugin;

use crate::host::command::LayoutRequestSet;
use crate::stack::ActiveTabParam;

pub(super) struct SynchronizePanesPlugin;

impl Plugin for SynchronizePanesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CommandMessagePlugin {
            registrations: &[ToggleSynchronizePanesRequest::COMMAND_MESSAGE],
        })
        .add_plugins(WorkspaceStoredPlugin::<SynchronizePanes>::default())
        .add_message::<ToggleSynchronizePanesRequest>()
        .add_systems(Update, toggle.in_set(LayoutRequestSet::Handle));
    }
}

#[vmux_manifest::command::command("synchronize_panes")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToggleSynchronizePanesRequest;

fn toggle(
    mut requests: PopulatedMessageReader<ToggleSynchronizePanesRequest>,
    active_tab: ActiveTabParam,
    synced: Query<(), With<SynchronizePanes>>,
    mut commands: Commands,
) {
    let count = requests.read().count();
    if count.is_multiple_of(2) {
        return;
    }
    let Some(tab) = active_tab.get() else {
        return;
    };
    if synced.contains(tab) {
        commands.entity(tab).remove::<SynchronizePanes>();
    } else {
        commands.entity(tab).insert(SynchronizePanes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::space::Space;
    use crate::tab::TabBundle;
    use vmux_ecs::Active;
    use vmux_ecs::LastActivatedAt;

    #[test]
    fn toggle_synchronize_panes_flips_marker_on_active_tab() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            SynchronizePanesPlugin,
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

        app.world_mut().write_message(ToggleSynchronizePanesRequest);
        app.update();
        assert!(app.world().get::<SynchronizePanes>(tab).is_some());

        app.world_mut().write_message(ToggleSynchronizePanesRequest);
        app.update();
        assert!(app.world().get::<SynchronizePanes>(tab).is_none());
    }
}
