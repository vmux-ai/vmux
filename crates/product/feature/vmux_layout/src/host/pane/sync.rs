use bevy::prelude::*;
use moonshine_save::prelude::*;
use vmux_ecs::store::WorkspaceStoredPlugin;

use crate::host::command::LayoutRequestSet;
use crate::stack::ActiveTabParam;

pub(super) struct SynchronizePanesPlugin;

impl Plugin for SynchronizePanesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(vmux_feature::command::CommandMessagePlugin {
            registrations: &[ToggleSynchronizePanesRequest::COMMAND_MESSAGE],
        })
        .add_plugins(WorkspaceStoredPlugin::<SynchronizePanes>::default())
        .add_message::<ToggleSynchronizePanesRequest>()
        .add_systems(Update, toggle.in_set(LayoutRequestSet::Handle));
    }
}

#[derive(Component, Reflect, Default, Clone, Copy, Debug, PartialEq, Eq)]
#[component(storage = "SparseSet")]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::pane"]
#[require(Save)]
pub struct SynchronizePanes;

#[vmux_feature::command::command("synchronize_panes")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToggleSynchronizePanesRequest;

fn toggle(
    mut requests: MessageReader<ToggleSynchronizePanesRequest>,
    active_tab: ActiveTabParam,
    synced: Query<(), With<SynchronizePanes>>,
    mut commands: Commands,
) {
    let count = requests.read().count();
    if count == 0 || count.is_multiple_of(2) {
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
    use crate::tab::Tab;
    use vmux_ecs::Active;
    use vmux_ecs::LastActivatedAt;

    #[test]
    fn toggle_synchronize_panes_flips_marker_on_active_tab() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, SynchronizePanesPlugin));
        let space = app.world_mut().spawn((Space, Active)).id();
        let tab = app
            .world_mut()
            .spawn((Tab::bundle(), Active, LastActivatedAt(1), ChildOf(space)))
            .id();

        app.world_mut().write_message(ToggleSynchronizePanesRequest);
        app.update();
        assert!(app.world().get::<SynchronizePanes>(tab).is_some());

        app.world_mut().write_message(ToggleSynchronizePanesRequest);
        app.update();
        assert!(app.world().get::<SynchronizePanes>(tab).is_none());
    }
}
