use std::marker::PhantomData;

use crate::channel::wire::{
    BinEvent, PageReady, UiEvent as UiEventContract, UiEventPermissions, UiEventRegistrar,
    UiEventSet, UiPermissionAllowed,
};
use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Commands, In, Query, With};
use rkyv::api::high::{HighDeserializer, HighValidator};
use rkyv::bytecheck::CheckBytes;
use rkyv::rancor::Error;
use serde::de::DeserializeOwned;

use super::{
    RegisteredUiPermissions, UiEvent, UiEventDispatchers, UiIpcBlocked, UiIpcEpoch,
    UiIpcGeneration, UiIpcNavigationRevision, UiIpcPlugin, UiReceiveRaw,
};

#[crate::phantom_default]
pub struct UiIpcEventPlugin<E>(PhantomData<fn() -> E>);

impl<E: UiEventSet> Plugin for UiIpcEventPlugin<E> {
    fn build(&self, app: &mut App) {
        let mut registrar = EventAppRegistrar(app);
        E::register_all(&mut registrar);
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<UiIpcPlugin>(),
            "UiIpcEventPlugin requires vmux_ecs::UiIpcPlugin"
        );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

struct EventAppRegistrar<'a>(&'a mut App);

impl UiEventRegistrar for EventAppRegistrar<'_> {
    fn register<E>(&mut self)
    where
        E: UiEventContract + DeserializeOwned + rkyv::Archive + Send + Sync + 'static,
        E::Archived: rkyv::Deserialize<E, HighDeserializer<Error>>
            + for<'a> CheckBytes<HighValidator<'a, Error>>,
    {
        let existing = self
            .0
            .world_mut()
            .get_resource_or_init::<UiEventDispatchers>()
            .0
            .contains_key(E::id());
        if !existing {
            let system = self.0.register_system(deliver::<E>);
            self.0
                .world_mut()
                .resource_mut::<UiEventDispatchers>()
                .0
                .insert(E::id(), system);
            let permission: &'static [&'static str] = &[E::PERMISSION];
            let mut registered = self
                .0
                .world_mut()
                .get_resource_or_init::<RegisteredUiPermissions>();
            if !registered
                .0
                .iter()
                .any(|slice| slice.contains(&E::PERMISSION))
            {
                registered.0.push(permission);
            }
        }
    }
}

fn deliver<E>(
    In(event): In<UiReceiveRaw>,
    blocked: Query<(), With<UiIpcBlocked>>,
    authority: Query<(&UiIpcGeneration, &UiIpcNavigationRevision, &UiIpcEpoch)>,
    permissions: Query<&UiEventPermissions>,
    mut commands: Commands,
) where
    E: UiEventContract + DeserializeOwned + rkyv::Archive + Send + Sync + 'static,
    E::Archived: rkyv::Deserialize<E, HighDeserializer<Error>>
        + for<'a> CheckBytes<HighValidator<'a, Error>>,
{
    if event.id != PageReady::id() && blocked.contains(event.page) {
        return;
    }
    let Ok((generation, revision, epoch)) = authority.get(event.page) else {
        return;
    };
    if generation.0 == 0
        || revision.0 == 0
        || epoch.0 == 0
        || event.generation != generation.0
        || event.navigation_revision != revision.0
        || event.ipc_epoch != epoch.0
    {
        return;
    }
    if !UiPermissionAllowed::from((permissions.iter(), event.page_url.as_str(), E::PERMISSION)).0 {
        return;
    }
    let Ok(ui_event) = UiEvent::<E>::try_from(&event) else {
        return;
    };
    commands.trigger(ui_event);
}
