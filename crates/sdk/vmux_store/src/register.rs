use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_reflect::{GetTypeRegistration, Reflect, TypePath};

use crate::schema::StoreDomain;
use crate::snapshot::SaveEntity;
use crate::track::TrackDomainPlugin;

#[vmux_macro::phantom_default]
pub struct RegisterDomainPlugin<D, T>(PhantomData<fn() -> (D, T)>);

impl<D, T> Plugin for RegisterDomainPlugin<D, T>
where
    D: Send + Sync + 'static,
    T: Component + Reflect + TypePath + GetTypeRegistration,
{
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        app.register_type::<T>()
            .register_type_data::<T, StoreDomain<D>>()
            .add_plugins(TrackDomainPlugin::<D, With<SaveEntity>, T>::default());
    }
}
