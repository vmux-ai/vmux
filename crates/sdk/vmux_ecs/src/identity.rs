use std::any::TypeId;
use std::collections::HashMap;
use std::fmt::{self, Debug, Display, Formatter};
use std::hash::Hash;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, PostUpdate, Startup, Update};
use bevy_ecs::component::Immutable;
use bevy_ecs::prelude::*;

#[vmux_ecs::phantom_default]
pub struct IdentityIndexPlugin<I: Component<Mutability = Immutable>, M: Component = I>(
    PhantomData<fn() -> (I, M)>,
);

impl<I: Component<Mutability = Immutable> + Clone + Eq + Hash, M: Component> Plugin
    for IdentityIndexPlugin<I, M>
{
    fn build(&self, app: &mut App) {
        let set = IdentityIndexSet::of::<I, M>();
        app.init_resource::<IdentityIndex<I, M>>()
            .add_observer(on_add_marker::<I, M>)
            .add_observer(on_remove_marker::<I, M>)
            .add_observer(on_insert_id::<I, M>)
            .add_observer(on_discard_id::<I, M>)
            .add_observer(on_insert_owner::<I, M>)
            .add_observer(on_discard_owner::<I, M>)
            .add_systems(Startup, seed::<I, M>)
            .add_systems(Update, ApplyDeferred.in_set(set))
            .add_systems(PostUpdate, ApplyDeferred.in_set(set));
    }
}

#[vmux_ecs::system_set(typed)]
pub struct IdentityIndexSet(TypeId, TypeId);

#[derive(Resource)]
#[vmux_ecs::phantom_default]
pub struct IdentityIndex<I: Component, M: Component = I> {
    pub identities: IdentityMap<I>,
    pub scoped: IdentityMap<(Entity, I)>,
    marker: PhantomData<fn() -> M>,
}

pub struct IdentityMap<I> {
    entities: HashMap<I, Vec<Entity>>,
}

impl<I> Default for IdentityMap<I> {
    fn default() -> Self {
        Self {
            entities: HashMap::new(),
        }
    }
}

impl<I: Clone + Eq + Hash> IdentityMap<I> {
    pub fn entity(&self, id: &I) -> Result<Option<Entity>, IdentityLookupError<I>> {
        match self.entities.get(id).map(Vec::as_slice) {
            None | Some([]) => Ok(None),
            Some([entity]) => Ok(Some(*entity)),
            Some(_) => Err(IdentityLookupError::Duplicate(id.clone())),
        }
    }

    pub(crate) fn include(&mut self, id: I, entity: Entity) {
        let entries = self.entities.entry(id).or_default();
        if !entries.contains(&entity) {
            entries.push(entity);
        }
    }

    pub(crate) fn exclude(&mut self, id: &I, entity: Entity) {
        let Some(entries) = self.entities.get_mut(id) else {
            return;
        };
        entries.retain(|current| *current != entity);
        if entries.is_empty() {
            self.entities.remove(id);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdentityLookupError<I> {
    Duplicate(I),
}

impl<I: Debug> Display for IdentityLookupError<I> {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Duplicate(id) => write!(formatter, "duplicate ID {id:?}"),
        }
    }
}

fn seed<I: Component<Mutability = Immutable> + Clone + Eq + Hash, M: Component>(
    entities: Populated<(Entity, &I, Option<&ChildOf>), With<M>>,
    mut index: ResMut<IdentityIndex<I, M>>,
) {
    for (entity, id, owner) in &entities {
        index.identities.include(id.clone(), entity);
        if let Some(owner) = owner {
            index.scoped.include((owner.parent(), id.clone()), entity);
        }
    }
}

fn on_add_marker<I: Component<Mutability = Immutable> + Clone + Eq + Hash, M: Component>(
    trigger: On<Add<M>>,
    tracked: Query<(&I, Option<&ChildOf>)>,
    mut index: ResMut<IdentityIndex<I, M>>,
) {
    let Ok((id, owner)) = tracked.get(trigger.entity) else {
        return;
    };
    index.identities.include(id.clone(), trigger.entity);
    if let Some(owner) = owner {
        index
            .scoped
            .include((owner.parent(), id.clone()), trigger.entity);
    }
}

fn on_remove_marker<I: Component<Mutability = Immutable> + Clone + Eq + Hash, M: Component>(
    trigger: On<Remove<M>>,
    tracked: Query<(&I, Option<&ChildOf>)>,
    mut index: ResMut<IdentityIndex<I, M>>,
) {
    let Ok((id, owner)) = tracked.get(trigger.entity) else {
        return;
    };
    index.identities.exclude(id, trigger.entity);
    if let Some(owner) = owner {
        index
            .scoped
            .exclude(&(owner.parent(), id.clone()), trigger.entity);
    }
}

fn on_insert_id<I: Component<Mutability = Immutable> + Clone + Eq + Hash, M: Component>(
    trigger: On<Insert<I>>,
    tracked: Query<(&I, Option<&ChildOf>), With<M>>,
    mut index: ResMut<IdentityIndex<I, M>>,
) {
    let Ok((id, owner)) = tracked.get(trigger.entity) else {
        return;
    };
    index.identities.include(id.clone(), trigger.entity);
    if let Some(owner) = owner {
        index
            .scoped
            .include((owner.parent(), id.clone()), trigger.entity);
    }
}

fn on_discard_id<I: Component<Mutability = Immutable> + Clone + Eq + Hash, M: Component>(
    trigger: On<Discard<I>>,
    tracked: Query<(&I, Option<&ChildOf>), With<M>>,
    mut index: ResMut<IdentityIndex<I, M>>,
) {
    let Ok((id, owner)) = tracked.get(trigger.entity) else {
        return;
    };
    index.identities.exclude(id, trigger.entity);
    if let Some(owner) = owner {
        index
            .scoped
            .exclude(&(owner.parent(), id.clone()), trigger.entity);
    }
}

fn on_insert_owner<I: Component<Mutability = Immutable> + Clone + Eq + Hash, M: Component>(
    trigger: On<Insert<ChildOf>>,
    tracked: Query<(&I, &ChildOf), With<M>>,
    mut index: ResMut<IdentityIndex<I, M>>,
) {
    let Ok((id, owner)) = tracked.get(trigger.entity) else {
        return;
    };
    index
        .scoped
        .include((owner.parent(), id.clone()), trigger.entity);
}

fn on_discard_owner<I: Component<Mutability = Immutable> + Clone + Eq + Hash, M: Component>(
    trigger: On<Discard<ChildOf>>,
    tracked: Query<(&I, &ChildOf), With<M>>,
    mut index: ResMut<IdentityIndex<I, M>>,
) {
    let Ok((id, owner)) = tracked.get(trigger.entity) else {
        return;
    };
    index
        .scoped
        .exclude(&(owner.parent(), id.clone()), trigger.entity);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
    #[component(immutable)]
    struct Key(&'static str);

    #[derive(Component)]
    struct Primary;

    #[derive(Component)]
    struct Secondary;

    #[test]
    fn changed_removed_and_duplicate_ids_reconcile_without_stale_lookups() {
        let mut app = App::new();
        app.add_plugins(IdentityIndexPlugin::<Key, Primary>::default());
        let first = app.world_mut().spawn((Primary, Key("first"))).id();
        app.update();
        assert_eq!(
            (app.world().resource::<IdentityIndex<Key, Primary>>())
                .identities
                .entity(&Key("first")),
            Ok(Some(first))
        );

        app.world_mut().entity_mut(first).insert(Key("renamed"));
        app.update();
        let index = app.world().resource::<IdentityIndex<Key, Primary>>();
        assert_eq!(index.identities.entity(&Key("first")), Ok(None));
        assert_eq!(index.identities.entity(&Key("renamed")), Ok(Some(first)));

        let duplicate = app.world_mut().spawn((Primary, Key("renamed"))).id();
        app.update();
        assert_eq!(
            (app.world().resource::<IdentityIndex<Key, Primary>>())
                .identities
                .entity(&Key("renamed")),
            Err(IdentityLookupError::Duplicate(Key("renamed")))
        );

        app.world_mut().entity_mut(duplicate).remove::<Key>();
        app.update();
        assert_eq!(
            (app.world().resource::<IdentityIndex<Key, Primary>>())
                .identities
                .entity(&Key("renamed")),
            Ok(Some(first))
        );

        app.world_mut().entity_mut(first).remove::<Primary>();
        app.update();
        assert_eq!(
            (app.world().resource::<IdentityIndex<Key, Primary>>())
                .identities
                .entity(&Key("renamed")),
            Ok(None)
        );

        app.world_mut().entity_mut(first).insert(Primary);
        app.update();
        assert_eq!(
            (app.world().resource::<IdentityIndex<Key, Primary>>())
                .identities
                .entity(&Key("renamed")),
            Ok(Some(first))
        );
        app.world_mut().despawn(first);
        app.update();
        assert_eq!(
            (app.world().resource::<IdentityIndex<Key, Primary>>())
                .identities
                .entity(&Key("renamed")),
            Ok(None)
        );
    }

    #[test]
    fn owner_scopes_reconcile_reparenting_and_local_duplicates() {
        let mut app = App::new();
        app.add_plugins(IdentityIndexPlugin::<Key, Primary>::default());
        let first_root = app.world_mut().spawn_empty().id();
        let second_root = app.world_mut().spawn_empty().id();
        let first = app
            .world_mut()
            .spawn((Primary, Key("shared"), ChildOf(first_root)))
            .id();
        let second = app
            .world_mut()
            .spawn((Primary, Key("shared"), ChildOf(second_root)))
            .id();
        app.update();
        let index = app.world().resource::<IdentityIndex<Key, Primary>>();
        assert_eq!(
            index
                .scoped
                .entity(&(first_root, Key("shared").clone()))
                .map_err(|crate::IdentityLookupError::Duplicate((_, id))| {
                    crate::IdentityLookupError::Duplicate(id)
                }),
            Ok(Some(first))
        );
        assert_eq!(
            index
                .scoped
                .entity(&(second_root, Key("shared").clone()))
                .map_err(|crate::IdentityLookupError::Duplicate((_, id))| {
                    crate::IdentityLookupError::Duplicate(id)
                }),
            Ok(Some(second))
        );
        assert_eq!(
            index.identities.entity(&Key("shared")),
            Err(IdentityLookupError::Duplicate(Key("shared")))
        );
        app.world_mut()
            .entity_mut(first)
            .insert(ChildOf(second_root));
        app.update();
        let index = app.world().resource::<IdentityIndex<Key, Primary>>();
        assert_eq!(
            index
                .scoped
                .entity(&(first_root, Key("shared").clone()))
                .map_err(|crate::IdentityLookupError::Duplicate((_, id))| {
                    crate::IdentityLookupError::Duplicate(id)
                }),
            Ok(None)
        );
        assert_eq!(
            index
                .scoped
                .entity(&(second_root, Key("shared").clone()))
                .map_err(|crate::IdentityLookupError::Duplicate((_, id))| {
                    crate::IdentityLookupError::Duplicate(id)
                }),
            Err(IdentityLookupError::Duplicate(Key("shared")))
        );
        app.world_mut().entity_mut(first).remove::<ChildOf>();
        app.update();
        let index = app.world().resource::<IdentityIndex<Key, Primary>>();
        assert_eq!(
            index
                .scoped
                .entity(&(second_root, Key("shared").clone()))
                .map_err(|crate::IdentityLookupError::Duplicate((_, id))| {
                    crate::IdentityLookupError::Duplicate(id)
                }),
            Ok(Some(second))
        );
        app.world_mut().entity_mut(second).remove::<Primary>();
        app.update();
        assert_eq!(
            (app.world().resource::<IdentityIndex<Key, Primary>>())
                .scoped
                .entity(&(second_root, Key("shared").clone()))
                .map_err(|crate::IdentityLookupError::Duplicate((_, id))| {
                    crate::IdentityLookupError::Duplicate(id)
                }),
            Ok(None)
        );
    }

    #[test]
    fn markers_keep_indexes_for_the_same_id_type_independent() {
        let mut app = App::new();
        app.add_plugins((
            IdentityIndexPlugin::<Key, Primary>::default(),
            IdentityIndexPlugin::<Key, Secondary>::default(),
        ));
        let primary = app.world_mut().spawn((Primary, Key("shared"))).id();
        let secondary = app.world_mut().spawn((Secondary, Key("shared"))).id();
        app.update();
        assert_eq!(
            (app.world().resource::<IdentityIndex<Key, Primary>>())
                .identities
                .entity(&Key("shared")),
            Ok(Some(primary))
        );
        assert_eq!(
            (app.world().resource::<IdentityIndex<Key, Secondary>>())
                .identities
                .entity(&Key("shared")),
            Ok(Some(secondary))
        );
        app.world_mut().entity_mut(primary).remove::<Primary>();
        app.update();
        assert_eq!(
            (app.world().resource::<IdentityIndex<Key, Primary>>())
                .identities
                .entity(&Key("shared")),
            Ok(None)
        );
        assert_eq!(
            (app.world().resource::<IdentityIndex<Key, Secondary>>())
                .identities
                .entity(&Key("shared")),
            Ok(Some(secondary))
        );
    }
}
