use std::any::Any;
use std::sync::{Arc, OnceLock};

use rkyv::api::high::HighSerializer;
use rkyv::ser::allocator::ArenaHandle;
use rkyv::util::AlignedVec;

pub trait BinEvent: 'static {
    const ID: &'static str;
    const NAME: &'static str;
    const PERMISSION: &'static str;
    const VERSION: u16 = 1;

    fn id() -> &'static str {
        Self::ID
    }
}

pub trait HostEvent: BinEvent {}

pub type TypedPayloadEncoder = fn(&dyn Any) -> Arc<[u8]>;
type TypedPayload = (Arc<dyn Any + Send + Sync>, TypedPayloadEncoder);

#[derive(Clone, Default)]
pub struct UiEmitPayload {
    bytes: Arc<OnceLock<Arc<[u8]>>>,
    typed: Option<TypedPayload>,
}

impl UiEmitPayload {
    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        let cached = OnceLock::new();
        let _ = cached.set(bytes.into());
        Self {
            bytes: Arc::new(cached),
            typed: None,
        }
    }

    pub fn from_owned<C, P>(value: P) -> Self
    where
        C: HostEvent,
        P: Send
            + Sync
            + 'static
            + for<'a> rkyv::Serialize<
                HighSerializer<AlignedVec, ArenaHandle<'a>, rkyv::rancor::Error>,
            >,
    {
        let serialize: TypedPayloadEncoder = |value| {
            let value = value
                .downcast_ref::<P>()
                .unwrap_or_else(|| panic!("mismatched typed payload for host event {}", C::id()));
            rkyv::to_bytes::<rkyv::rancor::Error>(value)
                .unwrap_or_else(|error| {
                    panic!("failed to serialize host event {}: {error:?}", C::id())
                })
                .into_vec()
                .into()
        };
        Self {
            bytes: Arc::new(OnceLock::new()),
            typed: Some((Arc::new(value), serialize)),
        }
    }

    pub fn bytes(&self) -> &Arc<[u8]> {
        self.bytes.get_or_init(|| {
            let Some((value, encode)) = &self.typed else {
                return Arc::from([]);
            };
            encode(value.as_ref())
        })
    }

    pub fn typed(&self) -> Option<&Arc<dyn Any + Send + Sync>> {
        self.typed.as_ref().map(|(value, _)| value)
    }

    pub fn encoder(&self) -> Option<TypedPayloadEncoder> {
        self.typed.as_ref().map(|(_, encode)| *encode)
    }
}

pub trait UiEvent: BinEvent {}

pub trait UiEventRegistrar {
    fn register<E>(&mut self)
    where
        E: UiEvent + serde::de::DeserializeOwned + rkyv::Archive + Send + Sync + 'static,
        E::Archived: rkyv::Deserialize<E, rkyv::api::high::HighDeserializer<rkyv::rancor::Error>>
            + for<'a> rkyv::bytecheck::CheckBytes<
                rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>,
            >;
}

pub trait UiEventSet: 'static {
    const PERMISSIONS: crate::UiPermissionTable;

    fn register_all<R: UiEventRegistrar>(registrar: &mut R);
}

impl<E> UiEventSet for E
where
    E: UiEvent + serde::de::DeserializeOwned + rkyv::Archive + Send + Sync + 'static,
    E::Archived: rkyv::Deserialize<E, rkyv::api::high::HighDeserializer<rkyv::rancor::Error>>
        + for<'a> rkyv::bytecheck::CheckBytes<rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>>,
{
    const PERMISSIONS: crate::UiPermissionTable = crate::UiPermissionTable::single(E::PERMISSION);

    fn register_all<R: UiEventRegistrar>(registrar: &mut R) {
        registrar.register::<E>();
    }
}

impl UiEventSet for () {
    const PERMISSIONS: crate::UiPermissionTable = crate::UiPermissionTable::EMPTY;

    fn register_all<R: UiEventRegistrar>(_registrar: &mut R) {}
}

impl<T0: UiEventSet> UiEventSet for (T0,) {
    const PERMISSIONS: crate::UiPermissionTable = T0::PERMISSIONS;

    fn register_all<R: UiEventRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
    }
}

impl<T0: UiEventSet, T1: UiEventSet> UiEventSet for (T0, T1) {
    const PERMISSIONS: crate::UiPermissionTable = T0::PERMISSIONS.with_table(T1::PERMISSIONS);

    fn register_all<R: UiEventRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
    }
}

impl<T0: UiEventSet, T1: UiEventSet, T2: UiEventSet> UiEventSet for (T0, T1, T2) {
    const PERMISSIONS: crate::UiPermissionTable = T0::PERMISSIONS
        .with_table(T1::PERMISSIONS)
        .with_table(T2::PERMISSIONS);

    fn register_all<R: UiEventRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
        T2::register_all(registrar);
    }
}

impl<T0: UiEventSet, T1: UiEventSet, T2: UiEventSet, T3: UiEventSet> UiEventSet
    for (T0, T1, T2, T3)
{
    const PERMISSIONS: crate::UiPermissionTable = T0::PERMISSIONS
        .with_table(T1::PERMISSIONS)
        .with_table(T2::PERMISSIONS)
        .with_table(T3::PERMISSIONS);

    fn register_all<R: UiEventRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
        T2::register_all(registrar);
        T3::register_all(registrar);
    }
}

impl<T0: UiEventSet, T1: UiEventSet, T2: UiEventSet, T3: UiEventSet, T4: UiEventSet> UiEventSet
    for (T0, T1, T2, T3, T4)
{
    const PERMISSIONS: crate::UiPermissionTable = T0::PERMISSIONS
        .with_table(T1::PERMISSIONS)
        .with_table(T2::PERMISSIONS)
        .with_table(T3::PERMISSIONS)
        .with_table(T4::PERMISSIONS);

    fn register_all<R: UiEventRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
        T2::register_all(registrar);
        T3::register_all(registrar);
        T4::register_all(registrar);
    }
}

impl<T0: UiEventSet, T1: UiEventSet, T2: UiEventSet, T3: UiEventSet, T4: UiEventSet, T5: UiEventSet>
    UiEventSet for (T0, T1, T2, T3, T4, T5)
{
    const PERMISSIONS: crate::UiPermissionTable = T0::PERMISSIONS
        .with_table(T1::PERMISSIONS)
        .with_table(T2::PERMISSIONS)
        .with_table(T3::PERMISSIONS)
        .with_table(T4::PERMISSIONS)
        .with_table(T5::PERMISSIONS);

    fn register_all<R: UiEventRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
        T2::register_all(registrar);
        T3::register_all(registrar);
        T4::register_all(registrar);
        T5::register_all(registrar);
    }
}

impl<
    T0: UiEventSet,
    T1: UiEventSet,
    T2: UiEventSet,
    T3: UiEventSet,
    T4: UiEventSet,
    T5: UiEventSet,
    T6: UiEventSet,
> UiEventSet for (T0, T1, T2, T3, T4, T5, T6)
{
    const PERMISSIONS: crate::UiPermissionTable = T0::PERMISSIONS
        .with_table(T1::PERMISSIONS)
        .with_table(T2::PERMISSIONS)
        .with_table(T3::PERMISSIONS)
        .with_table(T4::PERMISSIONS)
        .with_table(T5::PERMISSIONS)
        .with_table(T6::PERMISSIONS);

    fn register_all<R: UiEventRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
        T2::register_all(registrar);
        T3::register_all(registrar);
        T4::register_all(registrar);
        T5::register_all(registrar);
        T6::register_all(registrar);
    }
}

impl<
    T0: UiEventSet,
    T1: UiEventSet,
    T2: UiEventSet,
    T3: UiEventSet,
    T4: UiEventSet,
    T5: UiEventSet,
    T6: UiEventSet,
    T7: UiEventSet,
> UiEventSet for (T0, T1, T2, T3, T4, T5, T6, T7)
{
    const PERMISSIONS: crate::UiPermissionTable = T0::PERMISSIONS
        .with_table(T1::PERMISSIONS)
        .with_table(T2::PERMISSIONS)
        .with_table(T3::PERMISSIONS)
        .with_table(T4::PERMISSIONS)
        .with_table(T5::PERMISSIONS)
        .with_table(T6::PERMISSIONS)
        .with_table(T7::PERMISSIONS);

    fn register_all<R: UiEventRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
        T2::register_all(registrar);
        T3::register_all(registrar);
        T4::register_all(registrar);
        T5::register_all(registrar);
        T6::register_all(registrar);
        T7::register_all(registrar);
    }
}

impl<
    T0: UiEventSet,
    T1: UiEventSet,
    T2: UiEventSet,
    T3: UiEventSet,
    T4: UiEventSet,
    T5: UiEventSet,
    T6: UiEventSet,
    T7: UiEventSet,
    T8: UiEventSet,
> UiEventSet for (T0, T1, T2, T3, T4, T5, T6, T7, T8)
{
    const PERMISSIONS: crate::UiPermissionTable = T0::PERMISSIONS
        .with_table(T1::PERMISSIONS)
        .with_table(T2::PERMISSIONS)
        .with_table(T3::PERMISSIONS)
        .with_table(T4::PERMISSIONS)
        .with_table(T5::PERMISSIONS)
        .with_table(T6::PERMISSIONS)
        .with_table(T7::PERMISSIONS)
        .with_table(T8::PERMISSIONS);

    fn register_all<R: UiEventRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
        T2::register_all(registrar);
        T3::register_all(registrar);
        T4::register_all(registrar);
        T5::register_all(registrar);
        T6::register_all(registrar);
        T7::register_all(registrar);
        T8::register_all(registrar);
    }
}

impl<
    T0: UiEventSet,
    T1: UiEventSet,
    T2: UiEventSet,
    T3: UiEventSet,
    T4: UiEventSet,
    T5: UiEventSet,
    T6: UiEventSet,
    T7: UiEventSet,
    T8: UiEventSet,
    T9: UiEventSet,
> UiEventSet for (T0, T1, T2, T3, T4, T5, T6, T7, T8, T9)
{
    const PERMISSIONS: crate::UiPermissionTable = T0::PERMISSIONS
        .with_table(T1::PERMISSIONS)
        .with_table(T2::PERMISSIONS)
        .with_table(T3::PERMISSIONS)
        .with_table(T4::PERMISSIONS)
        .with_table(T5::PERMISSIONS)
        .with_table(T6::PERMISSIONS)
        .with_table(T7::PERMISSIONS)
        .with_table(T8::PERMISSIONS)
        .with_table(T9::PERMISSIONS);

    fn register_all<R: UiEventRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
        T2::register_all(registrar);
        T3::register_all(registrar);
        T4::register_all(registrar);
        T5::register_all(registrar);
        T6::register_all(registrar);
        T7::register_all(registrar);
        T8::register_all(registrar);
        T9::register_all(registrar);
    }
}

impl<
    T0: UiEventSet,
    T1: UiEventSet,
    T2: UiEventSet,
    T3: UiEventSet,
    T4: UiEventSet,
    T5: UiEventSet,
    T6: UiEventSet,
    T7: UiEventSet,
    T8: UiEventSet,
    T9: UiEventSet,
    T10: UiEventSet,
> UiEventSet for (T0, T1, T2, T3, T4, T5, T6, T7, T8, T9, T10)
{
    const PERMISSIONS: crate::UiPermissionTable = T0::PERMISSIONS
        .with_table(T1::PERMISSIONS)
        .with_table(T2::PERMISSIONS)
        .with_table(T3::PERMISSIONS)
        .with_table(T4::PERMISSIONS)
        .with_table(T5::PERMISSIONS)
        .with_table(T6::PERMISSIONS)
        .with_table(T7::PERMISSIONS)
        .with_table(T8::PERMISSIONS)
        .with_table(T9::PERMISSIONS)
        .with_table(T10::PERMISSIONS);

    fn register_all<R: UiEventRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
        T2::register_all(registrar);
        T3::register_all(registrar);
        T4::register_all(registrar);
        T5::register_all(registrar);
        T6::register_all(registrar);
        T7::register_all(registrar);
        T8::register_all(registrar);
        T9::register_all(registrar);
        T10::register_all(registrar);
    }
}

impl<
    T0: UiEventSet,
    T1: UiEventSet,
    T2: UiEventSet,
    T3: UiEventSet,
    T4: UiEventSet,
    T5: UiEventSet,
    T6: UiEventSet,
    T7: UiEventSet,
    T8: UiEventSet,
    T9: UiEventSet,
    T10: UiEventSet,
    T11: UiEventSet,
> UiEventSet for (T0, T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11)
{
    const PERMISSIONS: crate::UiPermissionTable = T0::PERMISSIONS
        .with_table(T1::PERMISSIONS)
        .with_table(T2::PERMISSIONS)
        .with_table(T3::PERMISSIONS)
        .with_table(T4::PERMISSIONS)
        .with_table(T5::PERMISSIONS)
        .with_table(T6::PERMISSIONS)
        .with_table(T7::PERMISSIONS)
        .with_table(T8::PERMISSIONS)
        .with_table(T9::PERMISSIONS)
        .with_table(T10::PERMISSIONS)
        .with_table(T11::PERMISSIONS);

    fn register_all<R: UiEventRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
        T2::register_all(registrar);
        T3::register_all(registrar);
        T4::register_all(registrar);
        T5::register_all(registrar);
        T6::register_all(registrar);
        T7::register_all(registrar);
        T8::register_all(registrar);
        T9::register_all(registrar);
        T10::register_all(registrar);
        T11::register_all(registrar);
    }
}

pub trait AgentRequestContract: BinEvent {
    const AGENT_ID: &'static str = Self::ID;
}

#[vmux_api::ui_event(Copy, Default)]
#[cfg_attr(feature = "bevy", derive(bevy_ecs::component::Component))]
pub struct PageReady;

#[cfg(test)]
mod tests {
    use super::*;

    #[vmux_api::ui_event]
    struct DerivedOpenRequest;

    #[vmux_api::ui_event(version = 2)]
    struct ExplicitOpenRequest;

    #[vmux_api::host_event(version = 3)]
    struct TestEvent;

    #[vmux_api::host_event]
    struct FirstEvent;

    #[vmux_api::host_event]
    struct SecondEvent;

    #[vmux_api::agent]
    struct OpenAgentRequest;

    #[test]
    fn event_id_includes_its_protocol_version() {
        let id = TestEvent::id();
        assert_eq!(id, "test@3");
    }

    #[test]
    fn complete_event_names_do_not_collide() {
        let first = FirstEvent::id();
        let second = SecondEvent::id();
        assert_eq!(first, "first@1");
        assert_eq!(second, "second@1");
        assert_ne!(first, second);
    }

    #[test]
    fn derive_infers_event_contract_from_type_and_family() {
        assert_eq!(DerivedOpenRequest::id(), "derived_open@1");
        assert_eq!(DerivedOpenRequest::NAME, "derived_open");
        assert_eq!(DerivedOpenRequest::PERMISSION, "DerivedOpenRequest");
    }

    #[test]
    fn derive_accepts_explicit_event_contract() {
        assert_eq!(ExplicitOpenRequest::id(), "explicit_open@2");
        assert_eq!(ExplicitOpenRequest::NAME, "explicit_open");
    }

    #[test]
    fn agent_contract_uses_the_same_typed_id_contract() {
        assert_eq!(OpenAgentRequest::id(), "open_agent@1");
        assert_eq!(OpenAgentRequest::PERMISSION, "OpenAgentRequest");
    }
}
