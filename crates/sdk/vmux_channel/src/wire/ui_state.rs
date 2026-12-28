use rkyv::api::high::HighSerializer;
use rkyv::rancor::Error as RkyvError;
use rkyv::ser::allocator::ArenaHandle;
use rkyv::util::AlignedVec;

use super::{HostEvent, MAX_UI_CONTRACT_PERMISSIONS, UiPermissionTable};

pub trait UiState: HostEvent + Clone + Send + Sync + 'static {
    type Update: Clone + Send + Sync + 'static;

    const AUTO_DIFF: bool = false;

    fn from_updates(previous: Option<Self>, updates: Vec<Self::Update>) -> Self;
    fn apply_updates(&mut self, updates: Vec<Self::Update>);
    fn retain(&mut self);

    fn diff_from(&self, previous: &Self) -> Option<Self::Update> {
        let _ = previous;
        None
    }

    fn diff_updates(&mut self, updates: Vec<Self::Update>) -> Option<Self::Update> {
        self.apply_updates(updates);
        None
    }

    fn navigation_seed(&self) -> Option<Self> {
        None
    }

    fn navigation_ready(&self) -> bool {
        true
    }

    fn retained(&self) -> Option<Self> {
        let mut retained = self.clone();
        retained.retain();
        Some(retained)
    }
}

#[doc(hidden)]
pub struct UiStatePatchField<T>(pub Option<T>);

impl<'de, T> serde::Deserialize<'de> for UiStatePatchField<T>
where
    T: serde::Deserialize<'de>,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        T::deserialize(deserializer).map(|value| Self(Some(value)))
    }
}

pub trait UiStateProjection<P>: Default {
    fn apply(&mut self, patch: P);

    fn retain(&mut self) {}

    fn navigation_seed(&self) -> Option<Self> {
        None
    }

    fn navigation_ready(&self) -> bool {
        true
    }
}

#[derive(
    Debug,
    Clone,
    PartialEq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
#[serde(tag = "kind", content = "payload", rename_all = "snake_case")]
pub enum UiStateFrame<S, U> {
    Snapshot(S),
    Updates(Vec<U>),
}

pub trait UiStatePatch<T>: 'static {
    fn payload(&self) -> Option<&T>;

    fn deserialize_field<'de, D>(deserializer: D) -> Result<Option<T>, D::Error>
    where
        T: serde::Deserialize<'de>,
        D: serde::Deserializer<'de>,
    {
        T::deserialize(deserializer).map(Some)
    }
}

impl<T: 'static> UiStatePatch<T> for UiStatePatchField<T> {
    fn payload(&self) -> Option<&T> {
        self.0.as_ref()
    }
}

pub trait UiStateRegistrar {
    fn register<S>(&mut self)
    where
        S: UiState + serde::Serialize,
        S::Update: serde::Serialize,
        UiStateFrame<S, S::Update>:
            for<'a> rkyv::Serialize<HighSerializer<AlignedVec, ArenaHandle<'a>, RkyvError>>;
}

pub trait UiStateSet: 'static {
    const PERMISSIONS: UiPermissionTable;

    fn register_all<R: UiStateRegistrar>(registrar: &mut R);
}

impl<S> UiStateSet for S
where
    S: UiState + serde::Serialize,
    S::Update: serde::Serialize,
    UiStateFrame<S, S::Update>:
        for<'a> rkyv::Serialize<HighSerializer<AlignedVec, ArenaHandle<'a>, RkyvError>>,
{
    const PERMISSIONS: UiPermissionTable = {
        let mut table = UiPermissionTable::EMPTY;
        table.items[0] = S::PERMISSION;
        table.len = 1;
        table
    };

    fn register_all<R: UiStateRegistrar>(registrar: &mut R) {
        registrar.register::<S>();
    }
}

impl UiStateSet for () {
    const PERMISSIONS: UiPermissionTable = UiPermissionTable::EMPTY;

    fn register_all<R: UiStateRegistrar>(_registrar: &mut R) {}
}

impl<T0: UiStateSet> UiStateSet for (T0,) {
    const PERMISSIONS: UiPermissionTable = T0::PERMISSIONS;

    fn register_all<R: UiStateRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
    }
}

impl<T0: UiStateSet, T1: UiStateSet> UiStateSet for (T0, T1) {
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

    fn register_all<R: UiStateRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
    }
}

impl<T0: UiStateSet, T1: UiStateSet, T2: UiStateSet> UiStateSet for (T0, T1, T2) {
    const PERMISSIONS: UiPermissionTable = <(T0, (T1, T2)) as UiStateSet>::PERMISSIONS;

    fn register_all<R: UiStateRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
        T2::register_all(registrar);
    }
}

impl<T0: UiStateSet, T1: UiStateSet, T2: UiStateSet, T3: UiStateSet> UiStateSet
    for (T0, T1, T2, T3)
{
    const PERMISSIONS: UiPermissionTable = <(T0, (T1, T2, T3)) as UiStateSet>::PERMISSIONS;

    fn register_all<R: UiStateRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
        T2::register_all(registrar);
        T3::register_all(registrar);
    }
}

impl<T0: UiStateSet, T1: UiStateSet, T2: UiStateSet, T3: UiStateSet, T4: UiStateSet> UiStateSet
    for (T0, T1, T2, T3, T4)
{
    const PERMISSIONS: UiPermissionTable = <(T0, (T1, T2, T3, T4)) as UiStateSet>::PERMISSIONS;

    fn register_all<R: UiStateRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
        T2::register_all(registrar);
        T3::register_all(registrar);
        T4::register_all(registrar);
    }
}

impl<T0: UiStateSet, T1: UiStateSet, T2: UiStateSet, T3: UiStateSet, T4: UiStateSet, T5: UiStateSet>
    UiStateSet for (T0, T1, T2, T3, T4, T5)
{
    const PERMISSIONS: UiPermissionTable = <(T0, (T1, T2, T3, T4, T5)) as UiStateSet>::PERMISSIONS;

    fn register_all<R: UiStateRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
        T2::register_all(registrar);
        T3::register_all(registrar);
        T4::register_all(registrar);
        T5::register_all(registrar);
    }
}

impl<
    T0: UiStateSet,
    T1: UiStateSet,
    T2: UiStateSet,
    T3: UiStateSet,
    T4: UiStateSet,
    T5: UiStateSet,
    T6: UiStateSet,
> UiStateSet for (T0, T1, T2, T3, T4, T5, T6)
{
    const PERMISSIONS: UiPermissionTable =
        <(T0, (T1, T2, T3, T4, T5, T6)) as UiStateSet>::PERMISSIONS;

    fn register_all<R: UiStateRegistrar>(registrar: &mut R) {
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
    T0: UiStateSet,
    T1: UiStateSet,
    T2: UiStateSet,
    T3: UiStateSet,
    T4: UiStateSet,
    T5: UiStateSet,
    T6: UiStateSet,
    T7: UiStateSet,
> UiStateSet for (T0, T1, T2, T3, T4, T5, T6, T7)
{
    const PERMISSIONS: UiPermissionTable =
        <(T0, (T1, T2, T3, T4, T5, T6, T7)) as UiStateSet>::PERMISSIONS;

    fn register_all<R: UiStateRegistrar>(registrar: &mut R) {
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
    T0: UiStateSet,
    T1: UiStateSet,
    T2: UiStateSet,
    T3: UiStateSet,
    T4: UiStateSet,
    T5: UiStateSet,
    T6: UiStateSet,
    T7: UiStateSet,
    T8: UiStateSet,
> UiStateSet for (T0, T1, T2, T3, T4, T5, T6, T7, T8)
{
    const PERMISSIONS: UiPermissionTable =
        <(T0, (T1, T2, T3, T4, T5, T6, T7, T8)) as UiStateSet>::PERMISSIONS;

    fn register_all<R: UiStateRegistrar>(registrar: &mut R) {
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
    T0: UiStateSet,
    T1: UiStateSet,
    T2: UiStateSet,
    T3: UiStateSet,
    T4: UiStateSet,
    T5: UiStateSet,
    T6: UiStateSet,
    T7: UiStateSet,
    T8: UiStateSet,
    T9: UiStateSet,
> UiStateSet for (T0, T1, T2, T3, T4, T5, T6, T7, T8, T9)
{
    const PERMISSIONS: UiPermissionTable =
        <(T0, (T1, T2, T3, T4, T5, T6, T7, T8, T9)) as UiStateSet>::PERMISSIONS;

    fn register_all<R: UiStateRegistrar>(registrar: &mut R) {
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
    T0: UiStateSet,
    T1: UiStateSet,
    T2: UiStateSet,
    T3: UiStateSet,
    T4: UiStateSet,
    T5: UiStateSet,
    T6: UiStateSet,
    T7: UiStateSet,
    T8: UiStateSet,
    T9: UiStateSet,
    T10: UiStateSet,
> UiStateSet for (T0, T1, T2, T3, T4, T5, T6, T7, T8, T9, T10)
{
    const PERMISSIONS: UiPermissionTable =
        <(T0, (T1, T2, T3, T4, T5, T6, T7, T8, T9, T10)) as UiStateSet>::PERMISSIONS;

    fn register_all<R: UiStateRegistrar>(registrar: &mut R) {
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
    T0: UiStateSet,
    T1: UiStateSet,
    T2: UiStateSet,
    T3: UiStateSet,
    T4: UiStateSet,
    T5: UiStateSet,
    T6: UiStateSet,
    T7: UiStateSet,
    T8: UiStateSet,
    T9: UiStateSet,
    T10: UiStateSet,
    T11: UiStateSet,
> UiStateSet for (T0, T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11)
{
    const PERMISSIONS: UiPermissionTable =
        <(T0, (T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11)) as UiStateSet>::PERMISSIONS;

    fn register_all<R: UiStateRegistrar>(registrar: &mut R) {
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
