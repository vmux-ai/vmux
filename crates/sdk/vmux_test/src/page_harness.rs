use bevy_app::App;
use bevy_ecs::prelude::{ChildOf, Entity, children};
use rkyv::api::high::{HighDeserializer, HighSerializer, HighValidator};
use rkyv::bytecheck::CheckBytes;
use rkyv::ser::allocator::ArenaHandle;
use rkyv::util::AlignedVec;
use vmux_api::{
    UiEvent as UiEventContract, UiEventPermissions, UiState as UiStateContract, UiStateFrame,
};
use vmux_ecs::{
    PageMetadata, UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision, UiPageReady, UiReceiveRaw,
};

use crate::{RecordedEmit, TestPage};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TestPageHandle(pub Entity);

impl TestPageHandle {
    pub fn spawn(app: &mut App, url: &'static str, permissions: &'static [&'static str]) -> Self {
        let entity = app
            .world_mut()
            .spawn((
                TestPage,
                UiIpcGeneration(1),
                UiIpcNavigationRevision(1),
                UiIpcEpoch(1),
                PageMetadata {
                    url: url.to_string(),
                    ..Default::default()
                },
                children![UiEventPermissions {
                    url,
                    owns_subtree: false,
                    permissions,
                }],
            ))
            .id();
        Self(entity)
    }

    pub fn send_event<E>(self, app: &mut App, event: &E)
    where
        E: UiEventContract
            + for<'a> rkyv::Serialize<
                HighSerializer<AlignedVec, ArenaHandle<'a>, rkyv::rancor::Error>,
            >,
    {
        let world = app.world();
        let authority = (
            world.get::<UiIpcGeneration>(self.0).map_or(1, |v| v.0),
            world
                .get::<UiIpcNavigationRevision>(self.0)
                .map_or(1, |v| v.0),
            world.get::<UiIpcEpoch>(self.0).map_or(1, |v| v.0),
        );
        let url = world
            .get::<PageMetadata>(self.0)
            .map(|meta| meta.url.clone())
            .unwrap_or_default();
        app.world_mut()
            .write_message(UiReceiveRaw::from_event(self.0, url, authority, event));
    }

    pub fn trigger_ready(self, app: &mut App) {
        app.world_mut().trigger(UiPageReady { page: self.0 });
    }

    pub fn state_frames<S>(self, app: &mut App) -> Vec<UiStateFrame<S, S::Update>>
    where
        S: UiStateContract,
        UiStateFrame<S, S::Update>: rkyv::Archive,
        <UiStateFrame<S, S::Update> as rkyv::Archive>::Archived: rkyv::Deserialize<UiStateFrame<S, S::Update>, HighDeserializer<rkyv::rancor::Error>>
            + for<'a> CheckBytes<HighValidator<'a, rkyv::rancor::Error>>,
    {
        let world = app.world_mut();
        let mut records: Vec<(u64, Vec<u8>)> = world
            .query::<(&RecordedEmit, &ChildOf)>()
            .iter(world)
            .filter(|(emit, parent)| parent.parent() == self.0 && emit.id == S::id())
            .map(|(emit, _)| (emit.sequence, emit.payload.clone()))
            .collect();
        records.sort_by_key(|(sequence, _)| *sequence);
        records
            .into_iter()
            .filter_map(|(_, payload)| {
                rkyv::from_bytes::<UiStateFrame<S, S::Update>, rkyv::rancor::Error>(&payload).ok()
            })
            .collect()
    }

    pub fn last_state<S>(self, app: &mut App) -> Option<S>
    where
        S: UiStateContract,
        UiStateFrame<S, S::Update>: rkyv::Archive,
        <UiStateFrame<S, S::Update> as rkyv::Archive>::Archived: rkyv::Deserialize<UiStateFrame<S, S::Update>, HighDeserializer<rkyv::rancor::Error>>
            + for<'a> CheckBytes<HighValidator<'a, rkyv::rancor::Error>>,
    {
        let mut current = None;
        for frame in self.state_frames::<S>(app) {
            match frame {
                UiStateFrame::Snapshot(state) => current = Some(state),
                UiStateFrame::Updates(updates) => {
                    current = Some(S::from_updates(current.take(), updates));
                }
            }
        }
        current
    }
}
