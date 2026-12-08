use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Commands, In, Query, With};
use rkyv::bytecheck::CheckBytes;
use vmux_api::{
    BinEvent, PageReady, UiEvent as UiEventContract, UiEventPermissions, UiEventRegistrar,
    UiEventSet,
};

use super::{
    UiEvent, UiEventDispatchers, UiIpcBlocked, UiIpcEpoch, UiIpcGeneration,
    UiIpcNavigationRevision, UiIpcPlugin, UiReceiveRaw,
};

#[crate::phantom_default]
pub struct UiIpcEventPlugin<E>(PhantomData<fn() -> E>);

impl<E: UiEventSet> Plugin for UiIpcEventPlugin<E> {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<UiIpcPlugin>() {
            app.add_plugins(UiIpcPlugin);
        }
        let mut registrar = EventAppRegistrar(app);
        E::register_all(&mut registrar);
    }

    fn is_unique(&self) -> bool {
        false
    }
}

struct EventAppRegistrar<'a>(&'a mut App);

impl UiEventRegistrar for EventAppRegistrar<'_> {
    fn register<E>(&mut self)
    where
        E: UiEventContract + rkyv::Archive + Send + Sync + 'static,
        E::Archived: rkyv::Deserialize<E, rkyv::api::high::HighDeserializer<rkyv::rancor::Error>>
            + for<'a> CheckBytes<rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>>,
    {
        let existing = self
            .0
            .world()
            .resource::<UiEventDispatchers>()
            .0
            .contains_key(E::id());
        if !existing {
            let system = self.0.register_system(deliver::<E>);
            self.0
                .world_mut()
                .resource_mut::<UiEventDispatchers>()
                .0
                .insert(E::id(), system);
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
    E: UiEventContract + rkyv::Archive + Send + Sync + 'static,
    E::Archived: rkyv::Deserialize<E, rkyv::api::high::HighDeserializer<rkyv::rancor::Error>>
        + for<'a> CheckBytes<rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>>,
{
    if event.id != PageReady::id() && blocked.contains(event.page) {
        return;
    }
    let Ok((generation, revision, epoch)) = authority.get(event.page) else {
        return;
    };
    if !super::surface::UiReceiveRawOps(&event).matches_authority(generation.0, revision.0, epoch.0)
    {
        return;
    }
    if !vmux_api::page::UiPermissionCheck::allows_page(
        permissions.iter(),
        &event.page_url,
        E::PERMISSION,
    ) {
        return;
    }
    let decoded =
        if (event.payload.as_ptr() as usize).is_multiple_of(std::mem::align_of::<E::Archived>()) {
            rkyv::from_bytes::<E, rkyv::rancor::Error>(&event.payload)
        } else {
            let mut aligned = rkyv::util::AlignedVec::<16>::with_capacity(event.payload.len());
            aligned.extend_from_slice(&event.payload);
            rkyv::from_bytes::<E, rkyv::rancor::Error>(&aligned)
        };
    let Ok(payload) = decoded else {
        return;
    };
    commands.trigger(UiEvent {
        page: event.page,
        payload,
    });
}
