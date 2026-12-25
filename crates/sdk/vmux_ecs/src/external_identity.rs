use std::any::TypeId;
use std::hash::Hash;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, PostUpdate, Startup, Update};
use bevy_ecs::component::Immutable;
use bevy_ecs::prelude::*;

use crate::identity::IdentityMap;

#[vmux_ecs::phantom_default]
pub struct ExternalIdentityIndexPlugin<
    P: Component<Mutability = Immutable>,
    I: Component<Mutability = Immutable>,
    M: Component,
>(PhantomData<fn() -> (P, I, M)>);

impl<
    P: Component<Mutability = Immutable> + Clone + Eq + Hash,
    I: Component<Mutability = Immutable> + Clone + Eq + Hash,
    M: Component,
> Plugin for ExternalIdentityIndexPlugin<P, I, M>
{
    fn build(&self, app: &mut App) {
        let set = ExternalIdentityIndexSet::of::<P, I, M>();
        app.init_resource::<ExternalIdentityIndex<P, I, M>>()
            .add_observer(on_add_marker::<P, I, M>)
            .add_observer(on_remove_marker::<P, I, M>)
            .add_observer(on_insert_provider::<P, I, M>)
            .add_observer(on_discard_provider::<P, I, M>)
            .add_observer(on_insert_id::<P, I, M>)
            .add_observer(on_discard_id::<P, I, M>)
            .add_systems(Startup, seed::<P, I, M>)
            .add_systems(Update, ApplyDeferred.in_set(set))
            .add_systems(PostUpdate, ApplyDeferred.in_set(set));
    }
}

#[vmux_ecs::system_set(typed)]
pub struct ExternalIdentityIndexSet(TypeId, TypeId, TypeId);

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ExternalIdentity<P, I> {
    pub provider: P,
    pub id: I,
}

#[derive(Resource)]
#[vmux_ecs::phantom_default]
pub struct ExternalIdentityIndex<P: Component, I: Component, M: Component> {
    pub identities: IdentityMap<ExternalIdentity<P, I>>,
    marker: PhantomData<fn() -> M>,
}

fn seed<
    P: Component<Mutability = Immutable> + Clone + Eq + Hash,
    I: Component<Mutability = Immutable> + Clone + Eq + Hash,
    M: Component,
>(
    entities: Populated<(Entity, &P, &I), With<M>>,
    mut index: ResMut<ExternalIdentityIndex<P, I, M>>,
) {
    for (entity, provider, id) in &entities {
        index.identities.include(
            ExternalIdentity {
                provider: provider.clone(),
                id: id.clone(),
            },
            entity,
        );
    }
}

fn on_add_marker<
    P: Component<Mutability = Immutable> + Clone + Eq + Hash,
    I: Component<Mutability = Immutable> + Clone + Eq + Hash,
    M: Component,
>(
    trigger: On<Add<M>>,
    tracked: Query<(&P, &I)>,
    mut index: ResMut<ExternalIdentityIndex<P, I, M>>,
) {
    let Ok((provider, id)) = tracked.get(trigger.entity) else {
        return;
    };
    index.identities.include(
        ExternalIdentity {
            provider: provider.clone(),
            id: id.clone(),
        },
        trigger.entity,
    );
}

fn on_remove_marker<
    P: Component<Mutability = Immutable> + Clone + Eq + Hash,
    I: Component<Mutability = Immutable> + Clone + Eq + Hash,
    M: Component,
>(
    trigger: On<Remove<M>>,
    tracked: Query<(&P, &I)>,
    mut index: ResMut<ExternalIdentityIndex<P, I, M>>,
) {
    let Ok((provider, id)) = tracked.get(trigger.entity) else {
        return;
    };
    index.identities.exclude(
        &ExternalIdentity {
            provider: provider.clone(),
            id: id.clone(),
        },
        trigger.entity,
    );
}

fn on_insert_provider<
    P: Component<Mutability = Immutable> + Clone + Eq + Hash,
    I: Component<Mutability = Immutable> + Clone + Eq + Hash,
    M: Component,
>(
    trigger: On<Insert<P>>,
    tracked: Query<(&P, &I), With<M>>,
    mut index: ResMut<ExternalIdentityIndex<P, I, M>>,
) {
    let Ok((provider, id)) = tracked.get(trigger.entity) else {
        return;
    };
    index.identities.include(
        ExternalIdentity {
            provider: provider.clone(),
            id: id.clone(),
        },
        trigger.entity,
    );
}

fn on_discard_provider<
    P: Component<Mutability = Immutable> + Clone + Eq + Hash,
    I: Component<Mutability = Immutable> + Clone + Eq + Hash,
    M: Component,
>(
    trigger: On<Discard<P>>,
    tracked: Query<(&P, &I), With<M>>,
    mut index: ResMut<ExternalIdentityIndex<P, I, M>>,
) {
    let Ok((provider, id)) = tracked.get(trigger.entity) else {
        return;
    };
    index.identities.exclude(
        &ExternalIdentity {
            provider: provider.clone(),
            id: id.clone(),
        },
        trigger.entity,
    );
}

fn on_insert_id<
    P: Component<Mutability = Immutable> + Clone + Eq + Hash,
    I: Component<Mutability = Immutable> + Clone + Eq + Hash,
    M: Component,
>(
    trigger: On<Insert<I>>,
    tracked: Query<(&P, &I), With<M>>,
    mut index: ResMut<ExternalIdentityIndex<P, I, M>>,
) {
    let Ok((provider, id)) = tracked.get(trigger.entity) else {
        return;
    };
    index.identities.include(
        ExternalIdentity {
            provider: provider.clone(),
            id: id.clone(),
        },
        trigger.entity,
    );
}

fn on_discard_id<
    P: Component<Mutability = Immutable> + Clone + Eq + Hash,
    I: Component<Mutability = Immutable> + Clone + Eq + Hash,
    M: Component,
>(
    trigger: On<Discard<I>>,
    tracked: Query<(&P, &I), With<M>>,
    mut index: ResMut<ExternalIdentityIndex<P, I, M>>,
) {
    let Ok((provider, id)) = tracked.get(trigger.entity) else {
        return;
    };
    index.identities.exclude(
        &ExternalIdentity {
            provider: provider.clone(),
            id: id.clone(),
        },
        trigger.entity,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
    #[component(immutable)]
    struct Provider(&'static str);

    #[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
    #[component(immutable)]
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
            primary.identities.entity(&crate::ExternalIdentity {
                provider: Provider("one").clone(),
                id: Key("shared").clone()
            }),
            Ok(Some(first))
        );
        assert_eq!(
            primary.identities.entity(&crate::ExternalIdentity {
                provider: Provider("two").clone(),
                id: Key("shared").clone()
            }),
            Ok(Some(other))
        );
        let secondary_index = app
            .world()
            .resource::<ExternalIdentityIndex<Provider, Key, Secondary>>();
        assert_eq!(
            secondary_index.identities.entity(&crate::ExternalIdentity {
                provider: Provider("one").clone(),
                id: Key("shared").clone()
            }),
            Ok(Some(secondary))
        );

        let duplicate = app
            .world_mut()
            .spawn((Primary, Provider("one"), Key("shared")))
            .id();
        app.update();
        assert!(
            (app.world()
                .resource::<ExternalIdentityIndex<Provider, Key, Primary>>())
            .identities
            .entity(&crate::ExternalIdentity {
                provider: Provider("one").clone(),
                id: Key("shared").clone()
            })
            .is_err()
        );
        app.world_mut().entity_mut(duplicate).despawn();
        app.world_mut().entity_mut(first).insert(Provider("three"));
        app.update();
        let primary = app
            .world()
            .resource::<ExternalIdentityIndex<Provider, Key, Primary>>();
        assert_eq!(
            primary.identities.entity(&crate::ExternalIdentity {
                provider: Provider("one").clone(),
                id: Key("shared").clone()
            }),
            Ok(None)
        );
        assert_eq!(
            primary.identities.entity(&crate::ExternalIdentity {
                provider: Provider("three").clone(),
                id: Key("shared").clone()
            }),
            Ok(Some(first))
        );
        app.world_mut().entity_mut(first).remove::<Key>();
        app.world_mut().entity_mut(other).remove::<Primary>();
        app.update();
        let primary = app
            .world()
            .resource::<ExternalIdentityIndex<Provider, Key, Primary>>();
        assert_eq!(
            primary.identities.entity(&crate::ExternalIdentity {
                provider: Provider("three").clone(),
                id: Key("shared").clone()
            }),
            Ok(None)
        );
        assert_eq!(
            primary.identities.entity(&crate::ExternalIdentity {
                provider: Provider("two").clone(),
                id: Key("shared").clone()
            }),
            Ok(None)
        );
    }
}
