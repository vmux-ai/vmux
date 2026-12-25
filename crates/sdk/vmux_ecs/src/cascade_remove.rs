use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;

#[vmux_ecs::phantom_default]
pub struct CascadeRemovePlugin<Trigger: Component, Target: Bundle>(
    PhantomData<fn() -> (Trigger, Target)>,
);

impl<Trigger: Component, Target: Bundle> Plugin for CascadeRemovePlugin<Trigger, Target> {
    fn build(&self, app: &mut App) {
        app.add_observer(remove::<Trigger, Target>);
    }
}

fn remove<Trigger: Component, Target: Bundle>(
    removed: On<Remove<Trigger>>,
    mut commands: Commands,
) {
    commands
        .entity(removed.event_target())
        .try_remove::<Target>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Component)]
    struct Owner;

    #[derive(Component)]
    struct CompanionA;

    #[derive(Component)]
    struct CompanionB;

    #[test]
    fn removing_trigger_component_removes_companion_bundle() {
        let mut app = App::new();
        app.add_plugins(CascadeRemovePlugin::<Owner, (CompanionA, CompanionB)>::default());
        let entity = app.world_mut().spawn((Owner, CompanionA, CompanionB)).id();

        app.world_mut().entity_mut(entity).remove::<Owner>();

        assert!(app.world().get::<CompanionA>(entity).is_none());
        assert!(app.world().get::<CompanionB>(entity).is_none());
    }

    #[test]
    fn despawning_owner_entity_does_not_panic() {
        let mut app = App::new();
        app.add_plugins(CascadeRemovePlugin::<Owner, CompanionA>::default());
        let entity = app.world_mut().spawn((Owner, CompanionA)).id();

        app.world_mut().despawn(entity);

        assert!(app.world().get_entity(entity).is_err());
    }
}
