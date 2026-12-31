use rkyv::rancor;
use std::any::Any;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use bevy_ecs::prelude::{Entity, EntityEvent};
use bevy_reflect::Reflect;
use rkyv::api::high::HighSerializer;
use rkyv::ser::allocator::ArenaHandle;
use rkyv::util::AlignedVec;
use vmux_api::HostEvent;

#[derive(Clone, Debug, Default)]
pub struct BinHostEmitReceipt(Arc<AtomicBool>);

impl From<&BinHostEmitReceipt> for bool {
    fn from(receipt: &BinHostEmitReceipt) -> Self {
        receipt.0.load(Ordering::Acquire)
    }
}

pub type BinPayloadEncoder = fn(&dyn Any) -> Arc<[u8]>;
type BinTypedPayload = (Arc<dyn Any + Send + Sync>, BinPayloadEncoder);

#[derive(Reflect, Clone, EntityEvent)]
#[reflect(opaque)]
pub struct BinHostEmitEvent {
    #[event_target]
    pub webview: Entity,
    pub id: &'static str,
    pub permission: &'static str,
    #[reflect(ignore)]
    payload: Arc<OnceLock<Arc<[u8]>>>,
    #[reflect(ignore)]
    typed: Option<BinTypedPayload>,
    pub surface_generation: u64,
    pub navigation_revision: u64,
    pub ipc_epoch: u64,
    #[reflect(ignore)]
    pub receipt: BinHostEmitReceipt,
}

impl fmt::Debug for BinHostEmitEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BinHostEmitEvent")
            .field("webview", &self.webview)
            .field("id", &self.id)
            .field("permission", &self.permission)
            .field("surface_generation", &self.surface_generation)
            .field("navigation_revision", &self.navigation_revision)
            .field("ipc_epoch", &self.ipc_epoch)
            .field("receipt", &self.receipt)
            .finish()
    }
}

type BinSerializer<'a> = HighSerializer<AlignedVec, ArenaHandle<'a>, rancor::Error>;

fn serialize_host_event<C, P>(
    webview: Entity,
    authority: Option<(u64, u64, u64)>,
    value: &P,
) -> BinHostEmitEvent
where
    C: HostEvent,
    P: for<'a> rkyv::Serialize<BinSerializer<'a>>,
{
    let payload = rkyv::to_bytes::<rancor::Error>(value)
        .unwrap_or_else(|error| {
            panic!(
                "failed to serialize binary host event {}: {error:?}",
                C::id()
            )
        })
        .into_vec();
    BinHostEmitEvent::from((
        webview,
        C::id(),
        C::PERMISSION,
        Arc::<[u8]>::from(payload),
        authority.unwrap_or_default(),
    ))
}

fn build_bin_host_emit(
    webview: Entity,
    id: &'static str,
    permission: &'static str,
    payload: OnceLock<Arc<[u8]>>,
    typed: Option<BinTypedPayload>,
    authority: (u64, u64, u64),
) -> BinHostEmitEvent {
    BinHostEmitEvent {
        webview,
        id,
        permission,
        payload: Arc::new(payload),
        typed,
        surface_generation: authority.0,
        navigation_revision: authority.1,
        ipc_epoch: authority.2,
        receipt: BinHostEmitReceipt::default(),
    }
}

impl
    From<(
        Entity,
        &'static str,
        &'static str,
        Arc<[u8]>,
        (u64, u64, u64),
    )> for BinHostEmitEvent
{
    fn from(
        (webview, id, permission, payload, authority): (
            Entity,
            &'static str,
            &'static str,
            Arc<[u8]>,
            (u64, u64, u64),
        ),
    ) -> Self {
        let cached = OnceLock::new();
        let _ = cached.set(payload);
        build_bin_host_emit(webview, id, permission, cached, None, authority)
    }
}

impl
    From<(
        Entity,
        &'static str,
        &'static str,
        Arc<dyn Any + Send + Sync>,
        BinPayloadEncoder,
        (u64, u64, u64),
    )> for BinHostEmitEvent
{
    fn from(
        (webview, id, permission, value, encode, authority): (
            Entity,
            &'static str,
            &'static str,
            Arc<dyn Any + Send + Sync>,
            BinPayloadEncoder,
            (u64, u64, u64),
        ),
    ) -> Self {
        build_bin_host_emit(
            webview,
            id,
            permission,
            OnceLock::new(),
            Some((value, encode)),
            authority,
        )
    }
}

impl<T: HostEvent + for<'a> rkyv::Serialize<BinSerializer<'a>>> From<(Entity, &T)>
    for BinHostEmitEvent
{
    fn from((webview, value): (Entity, &T)) -> Self {
        serialize_host_event::<T, T>(webview, None, value)
    }
}

impl AsRef<[u8]> for BinHostEmitEvent {
    fn as_ref(&self) -> &[u8] {
        self.payload.get_or_init(|| {
            self.typed
                .as_ref()
                .map_or_else(|| Arc::from([]), |(value, encode)| encode(value.as_ref()))
        })
    }
}

impl<'a> From<&'a BinHostEmitEvent> for Option<&'a (dyn Any + Send + Sync)> {
    fn from(event: &'a BinHostEmitEvent) -> Self {
        event.typed.as_ref().map(|(value, _)| value.as_ref())
    }
}

impl From<&BinHostEmitEvent> for () {
    fn from(event: &BinHostEmitEvent) {
        event.receipt.0.store(true, Ordering::Release);
    }
}

impl PartialEq<(u64, u64, u64)> for BinHostEmitEvent {
    fn eq(&self, &(surface_generation, navigation_revision, ipc_epoch): &(u64, u64, u64)) -> bool {
        self.surface_generation == surface_generation
            && self.navigation_revision == navigation_revision
            && self.ipc_epoch == ipc_epoch
            && surface_generation != 0
            && navigation_revision != 0
            && ipc_epoch != 0
    }
}

impl From<&BinHostEmitEvent> for (u64, u64, u64) {
    fn from(event: &BinHostEmitEvent) -> Self {
        (
            event.surface_generation,
            event.navigation_revision,
            event.ipc_epoch,
        )
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::prelude::Entity;
    use rkyv::rancor;

    use super::serialize_host_event;

    #[vmux_api::host_event]
    struct TestPayload {
        value: u32,
    }

    #[test]
    fn bin_host_emit_event_from_event_round_trips() {
        let original = TestPayload { value: 42 };
        let event = serialize_host_event::<TestPayload, TestPayload>(
            Entity::PLACEHOLDER,
            Some((3, 5, 7)),
            &original,
        );
        assert_eq!(event.id, "test_payload@1");
        assert_eq!(event.permission, "TestPayload");
        assert_eq!(<(u64, u64, u64)>::from(&event), (3, 5, 7));
        assert!(event == (3, 5, 7));
        assert!(event != (3, 6, 7));
        let recovered =
            rkyv::from_bytes::<TestPayload, rancor::Error>(event.as_ref()).expect("decode");
        assert_eq!(original, recovered);
    }
}
