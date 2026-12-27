use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use bevy_ecs::reflect::AppTypeRegistry;
pub use bevy_reflect::TypeRegistry;

pub trait Schema: Send + Sync + 'static {
    fn register(registry: &mut TypeRegistry);
}

#[crate::phantom_default]
pub struct TypesPlugin<S: Schema>(PhantomData<fn() -> S>);

impl<S: Schema> Plugin for TypesPlugin<S> {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        app.add_plugins(crate::PrimitivesPlugin)
            .init_resource::<AppTypeRegistry>();
        let mut registry = app.world().resource::<AppTypeRegistry>().write();
        S::register(&mut registry);
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::prelude::*;
    use bevy_ecs::reflect::ReflectComponent;
    use bevy_reflect::Reflect;
    use bevy_reflect::tuple_struct::DynamicTupleStruct;
    use std::any::TypeId;

    use super::*;

    #[derive(Component, Reflect)]
    #[reflect(Component)]
    struct Amount(i32);

    #[derive(Component, Reflect)]
    #[reflect(Component)]
    struct Label(String);

    #[crate::types(Amount, Label)]
    struct Declaration;

    #[test]
    fn declared_component_types_support_dynamic_insertion_after_repeated_registration() {
        let mut app = App::new();
        app.add_plugins((
            TypesPlugin::<Declaration>::default(),
            TypesPlugin::<Declaration>::default(),
        ));
        let registry = app.world().resource::<AppTypeRegistry>().clone();
        let registry = registry.read();
        let entity = app.world_mut().spawn_empty().id();
        let registration = registry.get(TypeId::of::<Amount>()).unwrap();
        let mut value = DynamicTupleStruct::default();
        value.set_represented_type(Some(registration.type_info()));
        value.insert(23i32);
        registration.data::<ReflectComponent>().unwrap().insert(
            &mut app.world_mut().entity_mut(entity),
            &value,
            &registry,
        );
        let registration = registry.get(TypeId::of::<Label>()).unwrap();
        let mut value = DynamicTupleStruct::default();
        value.set_represented_type(Some(registration.type_info()));
        value.insert(String::from("independent"));
        registration.data::<ReflectComponent>().unwrap().insert(
            &mut app.world_mut().entity_mut(entity),
            &value,
            &registry,
        );
        assert_eq!(app.world().get::<Amount>(entity).unwrap().0, 23);
        assert_eq!(app.world().get::<Label>(entity).unwrap().0, "independent");
    }
}
