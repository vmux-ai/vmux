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

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
pub enum UiWireFormat {
    #[default]
    Binary,
    Json,
}

#[derive(Bundle)]
pub struct UiSurface {
    pub metadata: crate::PageMetadata,
    pub permissions: UiEventPermissions,
    pub ready: UiIpcReady,
    pub format: UiWireFormat,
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
            format: UiWireFormat::Binary,
            generation: UiIpcGeneration(1),
            navigation_revision: UiIpcNavigationRevision(1),
            epoch: UiIpcEpoch(1),
        }
    }

    pub fn owning_subtree(mut self) -> Self {
        self.permissions.owns_subtree = true;
        self
    }

    pub fn json(mut self) -> Self {
        self.format = UiWireFormat::Json;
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

pub type TypedPayloadEncoder = fn(&dyn std::any::Any) -> Arc<[u8]>;
type TypedPayload = (Arc<dyn std::any::Any + Send + Sync>, TypedPayloadEncoder);

#[derive(Reflect, Clone, EntityEvent)]
#[reflect(opaque)]
pub struct UiEmitEvent {
    #[event_target]
    pub target: Entity,
    pub id: &'static str,
    pub permission: &'static str,
    #[reflect(ignore)]
    payload: Arc<std::sync::OnceLock<Arc<[u8]>>>,
    #[reflect(ignore)]
    #[allow(unknown_lints, vmux_ecs_ownership)]
    typed: Option<TypedPayload>,
    pub generation: u64,
    pub navigation_revision: u64,
    pub ipc_epoch: u64,
    #[reflect(ignore)]
    pub receipt: UiEmitReceipt,
}

impl std::fmt::Debug for UiEmitEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiEmitEvent")
            .field("target", &self.target)
            .field("id", &self.id)
            .field("permission", &self.permission)
            .field("generation", &self.generation)
            .field("navigation_revision", &self.navigation_revision)
            .field("ipc_epoch", &self.ipc_epoch)
            .field("receipt", &self.receipt)
            .finish()
    }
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
        let cached = std::sync::OnceLock::new();
        let _ = cached.set(payload.into());
        Self {
            target,
            id: C::id(),
            permission: C::PERMISSION,
            payload: Arc::new(cached),
            typed: None,
            generation,
            navigation_revision,
            ipc_epoch,
            receipt: UiEmitReceipt::default(),
        }
    }

    pub fn encode_owned<C, P>(target: Entity, authority: (u64, u64, u64), value: P) -> Self
    where
        C: HostEvent,
        P: Send
            + Sync
            + 'static
            + for<'a> rkyv::Serialize<
                HighSerializer<AlignedVec, ArenaHandle<'a>, rkyv::rancor::Error>,
            >,
    {
        let (generation, navigation_revision, ipc_epoch) = authority;
        Self {
            target,
            id: C::id(),
            permission: C::PERMISSION,
            payload: Arc::new(std::sync::OnceLock::new()),
            typed: Some((Arc::new(value), UiEmitEventOps::encode_any::<C, P>)),
            generation,
            navigation_revision,
            ipc_epoch,
            receipt: UiEmitReceipt::default(),
        }
    }
}

#[derive(Clone, Copy)]
pub struct UiEmitEventOps<'a>(pub &'a UiEmitEvent);

impl<'a> UiEmitEventOps<'a> {
    fn encode_any<C, P>(value: &dyn std::any::Any) -> Arc<[u8]>
    where
        C: HostEvent,
        P: 'static
            + for<'s> rkyv::Serialize<
                HighSerializer<AlignedVec, ArenaHandle<'s>, rkyv::rancor::Error>,
            >,
    {
        let value = value
            .downcast_ref::<P>()
            .unwrap_or_else(|| panic!("mismatched typed payload for host event {}", C::id()));
        rkyv::to_bytes::<rkyv::rancor::Error>(value)
            .unwrap_or_else(|error| panic!("failed to serialize host event {}: {error:?}", C::id()))
            .into_vec()
            .into()
    }

    pub fn payload(self) -> &'a Arc<[u8]> {
        self.0.payload.get_or_init(|| {
            let Some((value, encode)) = &self.0.typed else {
                return Arc::from([]);
            };
            encode(value.as_ref())
        })
    }

    pub fn typed_payload(self) -> Option<&'a Arc<dyn std::any::Any + Send + Sync>> {
        self.0.typed.as_ref().map(|(value, _)| value)
    }

    pub fn typed_encoder(self) -> Option<TypedPayloadEncoder> {
        self.0.typed.as_ref().map(|(_, encode)| *encode)
    }

    pub const fn matches_authority(
        self,
        generation: u64,
        navigation_revision: u64,
        ipc_epoch: u64,
    ) -> bool {
        self.0.generation == generation
            && self.0.navigation_revision == navigation_revision
            && self.0.ipc_epoch == ipc_epoch
            && generation != 0
            && navigation_revision != 0
            && ipc_epoch != 0
    }
}

#[derive(Clone, Debug, EntityEvent)]
pub struct UiEmitJsonEvent {
    #[event_target]
    pub target: Entity,
    pub id: &'static str,
    pub version: u16,
    pub permission: &'static str,
    pub json: String,
    pub generation: u64,
    pub navigation_revision: u64,
    pub ipc_epoch: u64,
    pub receipt: UiEmitReceipt,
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
    pub format: UiWireFormat,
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
            format: UiWireFormat::Binary,
            page_url: page_url.into(),
            generation,
            navigation_revision,
            ipc_epoch,
        }
    }

    pub fn from_json(
        page: Entity,
        page_url: impl Into<String>,
        authority: (u64, u64, u64),
        id: impl Into<String>,
        payload: impl Into<Vec<u8>>,
    ) -> Self {
        let (generation, navigation_revision, ipc_epoch) = authority;
        Self {
            page,
            id: id.into(),
            payload: payload.into(),
            format: UiWireFormat::Json,
            page_url: page_url.into(),
            generation,
            navigation_revision,
            ipc_epoch,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct UiReceiveRawOps<'a>(pub(super) &'a UiReceiveRaw);

impl UiReceiveRawOps<'_> {
    pub(super) fn matches_authority(self, generation: u64, revision: u64, epoch: u64) -> bool {
        generation != 0
            && revision != 0
            && epoch != 0
            && self.0.generation == generation
            && self.0.navigation_revision == revision
            && self.0.ipc_epoch == epoch
    }

    pub(super) fn decode<E>(self) -> Option<E>
    where
        E: serde::de::DeserializeOwned + rkyv::Archive,
        E::Archived: rkyv::Deserialize<E, rkyv::api::high::HighDeserializer<rkyv::rancor::Error>>
            + for<'b> rkyv::bytecheck::CheckBytes<
                rkyv::api::high::HighValidator<'b, rkyv::rancor::Error>,
            >,
    {
        match self.0.format {
            UiWireFormat::Binary => {
                if (self.0.payload.as_ptr() as usize)
                    .is_multiple_of(std::mem::align_of::<E::Archived>())
                {
                    rkyv::from_bytes::<E, rkyv::rancor::Error>(&self.0.payload).ok()
                } else {
                    let mut aligned =
                        rkyv::util::AlignedVec::<16>::with_capacity(self.0.payload.len());
                    aligned.extend_from_slice(&self.0.payload);
                    rkyv::from_bytes::<E, rkyv::rancor::Error>(&aligned).ok()
                }
            }
            UiWireFormat::Json => {
                let text = std::str::from_utf8(&self.0.payload).ok()?;
                match serde_json::from_str::<E>(text) {
                    Ok(value) => Some(value),
                    Err(_) if matches!(text.trim(), "" | "{}") => {
                        serde_json::from_str::<E>("null").ok()
                    }
                    Err(_) => None,
                }
            }
        }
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
