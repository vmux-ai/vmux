use std::any::TypeId;
use std::hash::Hash;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;

use crate::IdentityLookupError;
use crate::identity::IdentityMap;

#[allow(clippy::type_complexity)]
#[vmux_ecs::phantom_default]
pub struct ExternalIdentityIndexPlugin<P: Component, I: Component, M: Component>(
    PhantomData<fn() -> (P, I, M)>,
);

impl<P: Component + Clone + Eq + Hash, I: Component + Clone + Eq + Hash, M: Component> Plugin
    for ExternalIdentityIndexPlugin<P, I, M>
{
    fn build(&self, app: &mut App) {
        let set = ExternalIdentityIndexSet::of::<P, I, M>();
        app.init_resource::<ExternalIdentityIndex<P, I, M>>()
            .init_resource::<ExternalIdentityDirty<P, I, M>>()
            .add_observer(on_remove_provider::<P, I, M>)
            .add_observer(on_remove_id::<P, I, M>)
            .add_observer(on_remove_marker::<P, I, M>)
            .add_systems(Update, (ApplyDeferred, sync::<P, I, M>).chain().in_set(set))
            .add_systems(
                PostUpdate,
                (ApplyDeferred, sync::<P, I, M>).chain().in_set(set),
            );
    }
}

#[vmux_ecs::system_set(typed)]
pub struct ExternalIdentityIndexSet(TypeId, TypeId, TypeId);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ExternalIdentity<P, I> {
    pub provider: P,
    pub id: I,
}

#[derive(Resource)]
#[vmux_ecs::phantom_default]
pub struct ExternalIdentityIndex<P: Component, I: Component, M: Component> {
    identities: IdentityMap<ExternalIdentity<P, I>>,
    marker: PhantomData<fn() -> M>,
}

pub struct ExternalIdentityIndexOps<'a, P: Component, I: Component, M: Component>(
    pub &'a ExternalIdentityIndex<P, I, M>,
);

impl<P: Component + Clone + Eq + Hash, I: Component + Clone + Eq + Hash, M: Component>
    ExternalIdentityIndexOps<'_, P, I, M>
{
    pub fn entity(
        &self,
        provider: &P,
        id: &I,
    ) -> Result<Option<Entity>, IdentityLookupError<ExternalIdentity<P, I>>> {
        let key = ExternalIdentity {
            provider: provider.clone(),
            id: id.clone(),
        };
        self.0.identities.entity(&key)
    }
}

struct ExternalIdentityIndexMut<'a, P: Component, I: Component, M: Component>(
    &'a mut ExternalIdentityIndex<P, I, M>,
);

impl<P: Component + Clone + Eq + Hash, I: Component + Clone + Eq + Hash, M: Component>
    ExternalIdentityIndexMut<'_, P, I, M>
{
    fn include(&mut self, provider: P, id: I, entity: Entity) {
        let key = ExternalIdentity { provider, id };
        self.0.identities.include(key, entity);
    }
}

#[derive(Resource)]
#[vmux_ecs::phantom_default]
struct ExternalIdentityDirty<P: Component, I: Component, M: Component> {
    dirty: bool,
    #[allow(clippy::type_complexity)]
    marker: PhantomData<fn() -> (P, I, M)>,
}

fn on_remove_provider<P: Component, I: Component, M: Component>(
    trigger: On<Remove<P>>,
    tracked: Query<(), (With<I>, With<M>)>,
    mut dirty: ResMut<ExternalIdentityDirty<P, I, M>>,
) {
    if tracked.contains(trigger.entity) {
        dirty.dirty = true;
    }
}

fn on_remove_id<P: Component, I: Component, M: Component>(
    trigger: On<Remove<I>>,
    tracked: Query<(), (With<P>, With<M>)>,
    mut dirty: ResMut<ExternalIdentityDirty<P, I, M>>,
) {
    if tracked.contains(trigger.entity) {
        dirty.dirty = true;
    }
}

fn on_remove_marker<P: Component, I: Component, M: Component>(
    trigger: On<Remove<M>>,
    tracked: Query<(), (With<P>, With<I>)>,
    mut dirty: ResMut<ExternalIdentityDirty<P, I, M>>,
) {
    if tracked.contains(trigger.entity) {
        dirty.dirty = true;
    }
}

type Changes<'w, 's, P, I, M> =
    Query<'w, 's, (), (With<M>, Or<(Added<M>, Changed<P>, Changed<I>)>)>;

fn sync<P: Component + Clone + Eq + Hash, I: Component + Clone + Eq + Hash, M: Component>(
    entities: Query<(Entity, &P, &I), With<M>>,
    changes: Changes<P, I, M>,
    mut current: ResMut<ExternalIdentityIndex<P, I, M>>,
    mut dirty: ResMut<ExternalIdentityDirty<P, I, M>>,
) {
    if changes.is_empty() && !std::mem::take(&mut dirty.dirty) {
        return;
    }
    let mut next = ExternalIdentityIndex::default();
    for (entity, provider, id) in &entities {
        ExternalIdentityIndexMut(&mut next).include(provider.clone(), id.clone(), entity);
    }
    *current = next;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
    struct Provider(&'static str);

    #[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
    struct Key(&'static str);

    #[derive(Component)]
    struct Primary;

    #[derive(Component)]
    struct Secondary;

    #[test]
    fn providers_and_marker_scopes_keep_the_same_external_id_independent() {
        let mut app = App::new();
        app.add_plugins((
            ExternalIdentityIndexPlugin::<Provider, Key, Primary>::default(),
            ExternalIdentityIndexPlugin::<Provider, Key, Secondary>::default(),
        ));
        let first = app
            .world_mut()
            .spawn((Primary, Provider("one"), Key("shared")))
            .id();
        let other = app
            .world_mut()
            .spawn((Primary, Provider("two"), Key("shared")))
            .id();
        let secondary = app
            .world_mut()
            .spawn((Secondary, Provider("one"), Key("shared")))
            .id();
        app.update();
        let primary = app
            .world()
            .resource::<ExternalIdentityIndex<Provider, Key, Primary>>();
        assert_eq!(
            ExternalIdentityIndexOps(primary).entity(&Provider("one"), &Key("shared")),
            Ok(Some(first))
        );
        assert_eq!(
            ExternalIdentityIndexOps(primary).entity(&Provider("two"), &Key("shared")),
            Ok(Some(other))
        );
        let secondary_index = app
            .world()
            .resource::<ExternalIdentityIndex<Provider, Key, Secondary>>();
        assert_eq!(
            ExternalIdentityIndexOps(secondary_index).entity(&Provider("one"), &Key("shared")),
            Ok(Some(secondary))
        );

        let duplicate = app
            .world_mut()
            .spawn((Primary, Provider("one"), Key("shared")))
            .id();
        app.update();
        assert!(
            ExternalIdentityIndexOps(
                app.world()
                    .resource::<ExternalIdentityIndex<Provider, Key, Primary>>()
            )
            .entity(&Provider("one"), &Key("shared"))
            .is_err()
        );
        app.world_mut().entity_mut(duplicate).despawn();
        app.world_mut().entity_mut(first).insert(Provider("three"));
        app.update();
        let primary = app
            .world()
            .resource::<ExternalIdentityIndex<Provider, Key, Primary>>();
        assert_eq!(
            ExternalIdentityIndexOps(primary).entity(&Provider("one"), &Key("shared")),
            Ok(None)
        );
        assert_eq!(
            ExternalIdentityIndexOps(primary).entity(&Provider("three"), &Key("shared")),
            Ok(Some(first))
        );
        app.world_mut().entity_mut(first).remove::<Key>();
        app.world_mut().entity_mut(other).remove::<Primary>();
        app.update();
        let primary = app
            .world()
            .resource::<ExternalIdentityIndex<Provider, Key, Primary>>();
        assert_eq!(
            ExternalIdentityIndexOps(primary).entity(&Provider("three"), &Key("shared")),
            Ok(None)
        );
        assert_eq!(
            ExternalIdentityIndexOps(primary).entity(&Provider("two"), &Key("shared")),
            Ok(None)
        );
    }
}
