use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy_ecs::prelude::{Bundle, Component, Entity, EntityEvent, Message, ReflectComponent};
use bevy_reflect::Reflect;
use rkyv::api::high::HighSerializer;
use rkyv::ser::allocator::ArenaHandle;
use rkyv::util::AlignedVec;
use vmux_api::{HostEvent, UiEvent as UiEventContract, UiEventPermissions};

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
pub struct UiIpcGeneration(pub u64);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
pub struct UiIpcNavigationRevision(pub u64);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
pub struct UiIpcEpoch(pub u64);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
pub struct UiIpcBlocked;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
pub struct UiIpcReady;

#[derive(Bundle)]
pub struct UiSurface {
    pub metadata: crate::PageMetadata,
    pub permissions: UiEventPermissions,
    pub ready: UiIpcReady,
    pub generation: UiIpcGeneration,
    pub navigation_revision: UiIpcNavigationRevision,
    pub epoch: UiIpcEpoch,
}

impl UiSurface {
    pub fn new(
        url: &'static str,
        title: impl Into<String>,
        permissions: &'static [&'static str],
    ) -> Self {
        Self {
            metadata: crate::PageMetadata {
                title: title.into(),
                url: url.to_string(),
                icon: vmux_api::PageIcon::None,
                bg_color: None,
            },
            permissions: UiEventPermissions {
                url,
                owns_subtree: false,
                permissions,
            },
            ready: UiIpcReady,
            generation: UiIpcGeneration(1),
            navigation_revision: UiIpcNavigationRevision(1),
            epoch: UiIpcEpoch(1),
        }
    }

    pub fn owning_subtree(mut self) -> Self {
        self.permissions.owns_subtree = true;
        self
    }
}

#[derive(Clone, Debug, Default)]
pub struct UiEmitReceipt(Arc<AtomicBool>);

impl UiEmitReceipt {
    pub fn delivered(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    pub fn mark_delivered(&self) {
        self.0.store(true, Ordering::Release);
    }
}

#[derive(Reflect, Debug, Clone, EntityEvent)]
#[reflect(opaque)]
pub struct UiEmitEvent {
    #[event_target]
    pub target: Entity,
    pub id: &'static str,
    pub permission: &'static str,
    pub payload: Arc<[u8]>,
    pub generation: u64,
    pub navigation_revision: u64,
    pub ipc_epoch: u64,
    #[reflect(ignore)]
    pub receipt: UiEmitReceipt,
}

impl UiEmitEvent {
    pub fn encode<C, P>(target: Entity, authority: (u64, u64, u64), value: &P) -> Self
    where
        C: HostEvent,
        P: for<'a> rkyv::Serialize<
                HighSerializer<AlignedVec, ArenaHandle<'a>, rkyv::rancor::Error>,
            >,
    {
        let payload = rkyv::to_bytes::<rkyv::rancor::Error>(value)
            .unwrap_or_else(|error| panic!("failed to serialize host event {}: {error:?}", C::id()))
            .into_vec();
        let (generation, navigation_revision, ipc_epoch) = authority;
        Self {
            target,
            id: C::id(),
            permission: C::PERMISSION,
            payload: payload.into(),
            generation,
            navigation_revision,
            ipc_epoch,
            receipt: UiEmitReceipt::default(),
        }
    }

    pub const fn matches_authority(
        &self,
        generation: u64,
        navigation_revision: u64,
        ipc_epoch: u64,
    ) -> bool {
        self.generation == generation
            && self.navigation_revision == navigation_revision
            && self.ipc_epoch == ipc_epoch
            && generation != 0
            && navigation_revision != 0
            && ipc_epoch != 0
    }
}

#[derive(Clone, Copy, Debug, EntityEvent)]
pub struct UiPageReady {
    #[event_target]
    pub page: Entity,
}

#[derive(Clone, Copy, Debug, EntityEvent)]
pub struct UiPageActivated {
    #[event_target]
    pub page: Entity,
}

#[derive(Message, Clone, Debug)]
pub struct UiReceiveRaw {
    pub page: Entity,
    pub id: String,
    pub payload: Vec<u8>,
    pub page_url: String,
    pub generation: u64,
    pub navigation_revision: u64,
    pub ipc_epoch: u64,
}

impl UiReceiveRaw {
    pub fn from_event<E>(
        page: Entity,
        page_url: impl Into<String>,
        authority: (u64, u64, u64),
        value: &E,
    ) -> Self
    where
        E: UiEventContract
            + for<'a> rkyv::Serialize<
                HighSerializer<AlignedVec, ArenaHandle<'a>, rkyv::rancor::Error>,
            >,
    {
        let payload = rkyv::to_bytes::<rkyv::rancor::Error>(value)
            .unwrap_or_else(|error| panic!("failed to serialize UI event {}: {error:?}", E::id()))
            .into_vec();
        let (generation, navigation_revision, ipc_epoch) = authority;
        Self {
            page,
            id: E::id().to_string(),
            payload,
            page_url: page_url.into(),
            generation,
            navigation_revision,
            ipc_epoch,
        }
    }

    pub(super) fn matches_authority(&self, generation: u64, revision: u64, epoch: u64) -> bool {
        generation != 0
            && revision != 0
            && epoch != 0
            && self.generation == generation
            && self.navigation_revision == revision
            && self.ipc_epoch == epoch
    }
}

#[derive(Debug, EntityEvent)]
pub struct UiEvent<M: Send + Sync + 'static> {
    #[event_target]
    pub page: Entity,
    pub payload: M,
}

impl<M: Send + Sync + 'static> Deref for UiEvent<M> {
    type Target = M;

    fn deref(&self) -> &Self::Target {
        &self.payload
    }
}

impl<M: Send + Sync + 'static> DerefMut for UiEvent<M> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.payload
    }
}
