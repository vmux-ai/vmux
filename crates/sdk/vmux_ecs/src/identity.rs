use std::any::TypeId;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;

#[vmux_ecs::phantom_default]
pub struct IdentityIndexPlugin<I: Component, M: Component = I>(PhantomData<fn() -> (I, M)>);

impl<I: Component + Clone + Eq + Hash, M: Component> Plugin for IdentityIndexPlugin<I, M> {
    fn build(&self, app: &mut App) {
        let set = IdentityIndexSet::of::<I, M>();
        app.init_resource::<IdentityIndex<I, M>>()
            .init_resource::<IdentityIndexDirty<I, M>>()
            .add_observer(on_remove_id::<I, M>)
            .add_observer(on_remove_marker::<I, M>)
            .add_observer(on_remove_owner::<I, M>)
            .add_systems(Update, (ApplyDeferred, sync::<I, M>).chain().in_set(set))
            .add_systems(
                PostUpdate,
                (ApplyDeferred, sync::<I, M>).chain().in_set(set),
            );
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
    #[allow(unknown_lints, vmux_ecs_ownership)]
    entities: HashMap<I, Entity>,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    duplicates: HashSet<I>,
}

impl<I> Default for IdentityMap<I> {
    fn default() -> Self {
        Self {
            entities: HashMap::new(),
            duplicates: HashSet::new(),
        }
    }
}

impl<I: Clone + Eq + Hash> IdentityMap<I> {
    pub fn entity(&self, id: &I) -> Result<Option<Entity>, IdentityLookupError<I>> {
        if self.duplicates.contains(id) {
            return Err(IdentityLookupError::Duplicate(id.clone()));
        }
        Ok(self.entities.get(id).copied())
    }

    pub(crate) fn include(&mut self, id: I, entity: Entity) {
        if self.entities.insert(id.clone(), entity).is_some() {
            self.duplicates.insert(id);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdentityLookupError<I> {
    Duplicate(I),
}

impl<I: std::fmt::Debug> std::fmt::Display for IdentityLookupError<I> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Duplicate(id) => write!(formatter, "duplicate ID {id:?}"),
        }
    }
}

#[derive(Resource)]
#[vmux_ecs::phantom_default]
struct IdentityIndexDirty<I: Component, M: Component> {
    dirty: bool,
    marker: PhantomData<fn() -> (I, M)>,
}

fn on_remove_id<I: Component, M: Component>(
    trigger: On<Remove<I>>,
    tracked: Query<(), With<M>>,
    mut dirty: ResMut<IdentityIndexDirty<I, M>>,
) {
    if tracked.contains(trigger.entity) {
        dirty.dirty = true;
    }
}

fn on_remove_marker<I: Component, M: Component>(
    trigger: On<Remove<M>>,
    tracked: Query<(), With<I>>,
    mut dirty: ResMut<IdentityIndexDirty<I, M>>,
) {
    if tracked.contains(trigger.entity) {
        dirty.dirty = true;
    }
}

fn on_remove_owner<I: Component, M: Component>(
    trigger: On<Remove<ChildOf>>,
    tracked: Query<(), (With<I>, With<M>)>,
    mut dirty: ResMut<IdentityIndexDirty<I, M>>,
) {
    if tracked.contains(trigger.entity) {
        dirty.dirty = true;
    }
}

#[derive(SystemParam)]
pub struct IdentityIndexWriter<'w, 's, I: Component + Clone + Eq + Hash, M: Component = I> {
    entities: Query<'w, 's, (Entity, &'static I, Option<&'static ChildOf>), With<M>>,
    changed: ChangedIdentities<'w, 's, I, M>,
    current: ResMut<'w, IdentityIndex<I, M>>,
    dirty: ResMut<'w, IdentityIndexDirty<I, M>>,
}

type ChangedIdentities<'w, 's, I, M> =
    Query<'w, 's, (), (With<M>, Or<(Added<M>, Changed<I>, Changed<ChildOf>)>)>;

impl<I: Component + Clone + Eq + Hash, M: Component> IdentityIndexWriter<'_, '_, I, M> {
    pub fn rebuild(&mut self) {
        if self.changed.is_empty() && !std::mem::take(&mut self.dirty.dirty) {
            return;
        }
        let mut next = IdentityIndex::default();
        for (entity, id, owner) in &self.entities {
            if let Some(owner) = owner {
                next.scoped.include((owner.parent(), id.clone()), entity);
            }
            next.identities.include(id.clone(), entity);
        }
        *self.current = next;
    }
}

fn sync<I: Component + Clone + Eq + Hash, M: Component>(mut index: IdentityIndexWriter<I, M>) {
    index.rebuild();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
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
