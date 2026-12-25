use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryFilter;

#[vmux_ecs::phantom_default]
pub struct DespawnChildrenOnRemovePlugin<
    Trigger: Component,
    Filter: QueryFilter + Send + Sync + 'static = (),
>(PhantomData<fn() -> (Trigger, Filter)>);

impl<Trigger: Component, Filter: QueryFilter + Send + Sync + 'static> Plugin
    for DespawnChildrenOnRemovePlugin<Trigger, Filter>
{
    fn build(&self, app: &mut App) {
        app.add_observer(despawn::<Trigger, Filter>);
    }
}

fn despawn<Trigger: Component, Filter: QueryFilter + Send + Sync + 'static>(
    removed: On<Remove<Trigger>>,
    children: Query<(Entity, &ChildOf), Filter>,
    mut commands: Commands,
) {
    let parent_entity = removed.event_target();
    for (child, parent) in &children {
        if parent.parent() == parent_entity {
            commands.entity(child).try_despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Component)]
    struct Scope;

    #[derive(Component)]
    struct EphemeralChild;

    #[derive(Component)]
    struct RetainedChild;

    #[test]
    fn removing_trigger_despawns_only_matching_children() {
        let mut app = App::new();
        app.add_plugins(DespawnChildrenOnRemovePlugin::<Scope, With<EphemeralChild>>::default());
        let parent = app.world_mut().spawn(Scope).id();
        let ephemeral = app
            .world_mut()
            .spawn((EphemeralChild, ChildOf(parent)))
            .id();
        let retained = app.world_mut().spawn((RetainedChild, ChildOf(parent))).id();

        app.world_mut().entity_mut(parent).remove::<Scope>();

        assert!(app.world().get_entity(ephemeral).is_err());
        assert!(app.world().get_entity(retained).is_ok());
    }
}
