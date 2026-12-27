use rkyv::rancor;
use std::any::Any;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use vmux_api::page::UiPermissionQuery;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Entity, EntityEvent, NonSend, On, Query, With};
use bevy_log::warn;
use bevy_reflect::Reflect;
use rkyv::api::high::HighSerializer;
use rkyv::ser::allocator::ArenaHandle;
use rkyv::util::AlignedVec;
use vmux_api::{HostEvent, UiEventPermissions};

use crate::core::prelude::{
    BinIpcBlocked, BinIpcEpoch, BinIpcNavigationRevision, BinIpcSurfaceGeneration, Browsers,
    emit_event_bytes,
};

#[derive(Clone, Debug, Default)]
pub struct BinHostEmitReceipt(Arc<AtomicBool>);

impl BinHostEmitReceipt {
    pub fn delivered(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    fn mark_delivered(&self) {
        self.0.store(true, Ordering::Release);
    }
}

pub type BinPayloadEncoder = fn(&dyn Any) -> Arc<[u8]>;
type BinTypedPayload = (Arc<dyn Any + Send + Sync>, BinPayloadEncoder);

#[derive(Reflect, Clone, EntityEvent)]
#[reflect(opaque)]
pub struct BinHostEmitEvent {
    #[event_target]
    webview: Entity,
    id: &'static str,
    permission: &'static str,
    #[reflect(ignore)]
    payload: Arc<OnceLock<Arc<[u8]>>>,
    #[reflect(ignore)]
    typed: Option<BinTypedPayload>,
    surface_generation: u64,
    navigation_revision: u64,
    ipc_epoch: u64,
    #[reflect(ignore)]
    receipt: BinHostEmitReceipt,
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
    BinHostEmitEvent::from_raw(
        webview,
        C::id(),
        C::PERMISSION,
        payload.into(),
        authority.unwrap_or_default(),
    )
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

impl BinHostEmitEvent {
    pub fn from_raw(
        webview: Entity,
        id: &'static str,
        permission: &'static str,
        payload: Arc<[u8]>,
        authority: (u64, u64, u64),
    ) -> Self {
        let cached = OnceLock::new();
        let _ = cached.set(payload);
        build_bin_host_emit(webview, id, permission, cached, None, authority)
    }

    pub fn from_typed(
        webview: Entity,
        id: &'static str,
        permission: &'static str,
        value: Arc<dyn Any + Send + Sync>,
        encode: BinPayloadEncoder,
        authority: (u64, u64, u64),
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

    pub fn from_event<T: HostEvent + for<'a> rkyv::Serialize<BinSerializer<'a>>>(
        webview: Entity,
        value: &T,
    ) -> Self {
        serialize_host_event::<T, T>(webview, None, value)
    }

    pub fn from_event_at<T: HostEvent + for<'a> rkyv::Serialize<BinSerializer<'a>>>(
        webview: Entity,
        authority: (u64, u64, u64),
        value: &T,
    ) -> Self {
        serialize_host_event::<T, T>(webview, Some(authority), value)
    }

    pub fn from_payload<C: HostEvent, P: for<'a> rkyv::Serialize<BinSerializer<'a>>>(
        webview: Entity,
        value: &P,
    ) -> Self {
        serialize_host_event::<C, P>(webview, None, value)
    }

    pub fn from_payload_at<C: HostEvent, P: for<'a> rkyv::Serialize<BinSerializer<'a>>>(
        webview: Entity,
        authority: (u64, u64, u64),
        value: &P,
    ) -> Self {
        serialize_host_event::<C, P>(webview, Some(authority), value)
    }

    pub const fn webview(&self) -> Entity {
        self.webview
    }

    pub const fn id(&self) -> &'static str {
        self.id
    }

    pub const fn permission(&self) -> &'static str {
        self.permission
    }

    pub fn payload(&self) -> &[u8] {
        self.payload.get_or_init(|| {
            self.typed
                .as_ref()
                .map_or_else(|| Arc::from([]), |(value, encode)| encode(value.as_ref()))
        })
    }

    pub fn typed_payload(&self) -> Option<&(dyn Any + Send + Sync)> {
        self.typed.as_ref().map(|(value, _)| value.as_ref())
    }

    pub const fn authority(&self) -> (u64, u64, u64) {
        (
            self.surface_generation,
            self.navigation_revision,
            self.ipc_epoch,
        )
    }

    pub fn receipt(&self) -> BinHostEmitReceipt {
        self.receipt.clone()
    }

    pub fn mark_delivered(&self) {
        self.receipt.mark_delivered();
    }

    pub const fn matches_authority(
        &self,
        surface_generation: u64,
        navigation_revision: u64,
        ipc_epoch: u64,
    ) -> bool {
        self.surface_generation == surface_generation
            && self.navigation_revision == navigation_revision
            && self.ipc_epoch == ipc_epoch
            && surface_generation != 0
            && navigation_revision != 0
            && ipc_epoch != 0
    }
}

pub(super) struct BinHostEmitPlugin;

impl Plugin for BinHostEmitPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<BinHostEmitEvent>()
            .add_observer(bin_host_emit);
    }
}

fn bin_host_emit(
    trigger: On<BinHostEmitEvent>,
    browsers: NonSend<Browsers>,
    blocked: Query<(), With<BinIpcBlocked>>,
    authority: Query<(
        &BinIpcSurfaceGeneration,
        &BinIpcNavigationRevision,
        &BinIpcEpoch,
    )>,
    permissions: Query<&UiEventPermissions>,
) {
    if blocked.contains(trigger.webview()) {
        return;
    }
    let Ok((surface_generation, navigation_revision, ipc_epoch)) = authority.get(trigger.webview())
    else {
        return;
    };
    if !trigger.matches_authority(surface_generation.0, navigation_revision.0, ipc_epoch.0) {
        return;
    }
    let Some(page_url) = browsers.page_url(&trigger.webview()) else {
        return;
    };
    if !UiPermissionQuery::new(&page_url, trigger.permission()).allowed_by(permissions.iter()) {
        warn!(
            "blocked binary host event {} for unexpected page URL {page_url}",
            trigger.id()
        );
        return;
    }
    if emit_event_bytes(
        &browsers,
        &trigger.webview(),
        trigger.id(),
        trigger.payload(),
        trigger.authority(),
    ) {
        trigger.mark_delivered();
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::prelude::Entity;
    use rkyv::rancor;

    use super::BinHostEmitEvent;

    #[vmux_api::host_event]
    struct TestPayload {
        value: u32,
    }

    #[test]
    fn bin_host_emit_event_from_event_round_trips() {
        let original = TestPayload { value: 42 };
        let event = BinHostEmitEvent::from_event_at(Entity::PLACEHOLDER, (3, 5, 7), &original);
        assert_eq!(event.id(), "test_payload@1");
        assert_eq!(event.permission(), "TestPayload");
        assert_eq!(event.authority(), (3, 5, 7));
        assert!(event.matches_authority(3, 5, 7));
        assert!(!event.matches_authority(3, 6, 7));
        let recovered =
            rkyv::from_bytes::<TestPayload, rancor::Error>(event.payload()).expect("decode");
        assert_eq!(original, recovered);
    }
}
