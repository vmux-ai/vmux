use std::any::Any;
use std::marker::PhantomData;
use std::sync::{Arc, OnceLock};

use rkyv::api::high::{HighDeserializer, HighSerializer, HighValidator};
use rkyv::bytecheck::CheckBytes;
use rkyv::rancor::Error as RkyvError;
use rkyv::ser::allocator::ArenaHandle;
use rkyv::util::AlignedVec;
use serde::de::DeserializeOwned;

#[cfg(feature = "bevy")]
use bevy_ecs::component::Component;

use super::{MAX_UI_CONTRACT_PERMISSIONS, UiPermissionTable};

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
    pub typed: Option<TypedPayload>,
}

impl From<Vec<u8>> for UiEmitPayload {
    fn from(bytes: Vec<u8>) -> Self {
        let cached = OnceLock::new();
        let _ = cached.set(bytes.into());
        Self {
            bytes: Arc::new(cached),
            typed: None,
        }
    }
}

pub struct OwnedEmitPayload<C, P>(pub P, pub PhantomData<fn() -> C>);

impl<C, P> From<OwnedEmitPayload<C, P>> for UiEmitPayload
where
    C: HostEvent,
    P: Send
        + Sync
        + 'static
        + for<'a> rkyv::Serialize<HighSerializer<AlignedVec, ArenaHandle<'a>, RkyvError>>,
{
    fn from(owned: OwnedEmitPayload<C, P>) -> Self {
        let serialize: TypedPayloadEncoder = |value| {
            let value = value
                .downcast_ref::<P>()
                .unwrap_or_else(|| panic!("mismatched typed payload for host event {}", C::id()));
            rkyv::to_bytes::<RkyvError>(value)
                .unwrap_or_else(|error| {
                    panic!("failed to serialize host event {}: {error:?}", C::id())
                })
                .into_vec()
                .into()
        };
        Self {
            bytes: Arc::new(OnceLock::new()),
            typed: Some((Arc::new(owned.0), serialize)),
        }
    }
}

impl AsRef<[u8]> for UiEmitPayload {
    fn as_ref(&self) -> &[u8] {
        self.bytes.get_or_init(|| {
            let Some((value, encode)) = &self.typed else {
                return Arc::from([]);
            };
            encode(value.as_ref())
        })
    }
}

impl From<&UiEmitPayload> for Arc<[u8]> {
    fn from(payload: &UiEmitPayload) -> Self {
        Arc::clone(payload.bytes.get_or_init(|| {
            let Some((value, encode)) = &payload.typed else {
                return Arc::from([]);
            };
            encode(value.as_ref())
        }))
    }
}

pub trait UiEvent: BinEvent {}

pub trait UiEventRegistrar {
    fn register<E>(&mut self)
    where
        E: UiEvent + DeserializeOwned + rkyv::Archive + Send + Sync + 'static,
        E::Archived: rkyv::Deserialize<E, HighDeserializer<RkyvError>>
            + for<'a> CheckBytes<HighValidator<'a, RkyvError>>;
}

pub trait UiEventSet: 'static {
    const PERMISSIONS: UiPermissionTable;

    fn register_all<R: UiEventRegistrar>(registrar: &mut R);
}

impl<E> UiEventSet for E
where
    E: UiEvent + DeserializeOwned + rkyv::Archive + Send + Sync + 'static,
    E::Archived: rkyv::Deserialize<E, HighDeserializer<RkyvError>>
        + for<'a> CheckBytes<HighValidator<'a, RkyvError>>,
{
    const PERMISSIONS: UiPermissionTable = {
        let mut table = UiPermissionTable::EMPTY;
        table.items[0] = E::PERMISSION;
        table.len = 1;
        table
    };

    fn register_all<R: UiEventRegistrar>(registrar: &mut R) {
        registrar.register::<E>();
    }
}

impl UiEventSet for () {
    const PERMISSIONS: UiPermissionTable = UiPermissionTable::EMPTY;

    fn register_all<R: UiEventRegistrar>(_registrar: &mut R) {}
}

impl<T0: UiEventSet> UiEventSet for (T0,) {
    const PERMISSIONS: UiPermissionTable = T0::PERMISSIONS;

    fn register_all<R: UiEventRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
    }
}

impl<T0: UiEventSet, T1: UiEventSet> UiEventSet for (T0, T1) {
    const PERMISSIONS: UiPermissionTable = {
        let mut out = T0::PERMISSIONS;
        let other = T1::PERMISSIONS;
        let mut index = 0;
        while index < other.len {
            let permission = other.items[index];
            let mut exists = false;
            let mut cursor = 0;
            while cursor < out.len {
                let left = out.items[cursor].as_bytes();
                let right = permission.as_bytes();
                if left.len() == right.len() {
                    let mut same = true;
                    let mut byte = 0;
                    while byte < left.len() {
                        if left[byte] != right[byte] {
                            same = false;
                            break;
                        }
                        byte += 1;
                    }
                    if same {
                        exists = true;
                        break;
                    }
                }
                cursor += 1;
            }
            if !exists {
                assert!(
                    out.len < MAX_UI_CONTRACT_PERMISSIONS,
                    "UI contract exceeds maximum permission count"
                );
                out.items[out.len] = permission;
                out.len += 1;
            }
            index += 1;
        }
        out
    };

    fn register_all<R: UiEventRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
    }
}

impl<T0: UiEventSet, T1: UiEventSet, T2: UiEventSet> UiEventSet for (T0, T1, T2) {
    const PERMISSIONS: UiPermissionTable = <(T0, (T1, T2)) as UiEventSet>::PERMISSIONS;

    fn register_all<R: UiEventRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
        T2::register_all(registrar);
    }
}

impl<T0: UiEventSet, T1: UiEventSet, T2: UiEventSet, T3: UiEventSet> UiEventSet
    for (T0, T1, T2, T3)
{
    const PERMISSIONS: UiPermissionTable = <(T0, (T1, T2, T3)) as UiEventSet>::PERMISSIONS;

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
    const PERMISSIONS: UiPermissionTable = <(T0, (T1, T2, T3, T4)) as UiEventSet>::PERMISSIONS;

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
    const PERMISSIONS: UiPermissionTable = <(T0, (T1, T2, T3, T4, T5)) as UiEventSet>::PERMISSIONS;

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
    const PERMISSIONS: UiPermissionTable =
        <(T0, (T1, T2, T3, T4, T5, T6)) as UiEventSet>::PERMISSIONS;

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
    const PERMISSIONS: UiPermissionTable =
        <(T0, (T1, T2, T3, T4, T5, T6, T7)) as UiEventSet>::PERMISSIONS;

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
    const PERMISSIONS: UiPermissionTable =
        <(T0, (T1, T2, T3, T4, T5, T6, T7, T8)) as UiEventSet>::PERMISSIONS;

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
    const PERMISSIONS: UiPermissionTable =
        <(T0, (T1, T2, T3, T4, T5, T6, T7, T8, T9)) as UiEventSet>::PERMISSIONS;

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
    const PERMISSIONS: UiPermissionTable =
        <(T0, (T1, T2, T3, T4, T5, T6, T7, T8, T9, T10)) as UiEventSet>::PERMISSIONS;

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
    const PERMISSIONS: UiPermissionTable =
        <(T0, (T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11)) as UiEventSet>::PERMISSIONS;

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

#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
#[cfg_attr(feature = "bevy", derive(Component))]
pub struct PageReady;

impl BinEvent for PageReady {
    const ID: &'static str = "page_ready@1";
    const NAME: &'static str = "page_ready";
    const PERMISSION: &'static str = "PageReady";
}

impl UiEvent for PageReady {}
