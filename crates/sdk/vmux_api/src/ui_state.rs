pub trait UiState: crate::HostEvent + Clone + Send + Sync + 'static {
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
pub struct UiStatePatchField<T>(Option<T>);

impl<T> UiStatePatchField<T> {
    pub fn deserialize<'de, D>(deserializer: D) -> Result<Option<T>, D::Error>
    where
        T: serde::Deserialize<'de>,
        D: serde::Deserializer<'de>,
    {
        <Self as serde::Deserialize<'de>>::deserialize(deserializer).map(|field| field.0)
    }
}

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
}

pub trait UiStateRegistrar {
    fn register<S>(&mut self)
    where
        S: UiState + serde::Serialize,
        S::Update: serde::Serialize,
        UiStateFrame<S, S::Update>: for<'a> rkyv::Serialize<
                rkyv::api::high::HighSerializer<
                    rkyv::util::AlignedVec,
                    rkyv::ser::allocator::ArenaHandle<'a>,
                    rkyv::rancor::Error,
                >,
            >;
}

pub trait UiStateSet: 'static {
    const PERMISSIONS: crate::UiPermissionTable;

    fn register_all<R: UiStateRegistrar>(registrar: &mut R);
}

impl<S> UiStateSet for S
where
    S: UiState + serde::Serialize,
    S::Update: serde::Serialize,
    UiStateFrame<S, S::Update>: for<'a> rkyv::Serialize<
            rkyv::api::high::HighSerializer<
                rkyv::util::AlignedVec,
                rkyv::ser::allocator::ArenaHandle<'a>,
                rkyv::rancor::Error,
            >,
        >,
{
    const PERMISSIONS: crate::UiPermissionTable = crate::UiPermissionTable::single(S::PERMISSION);

    fn register_all<R: UiStateRegistrar>(registrar: &mut R) {
        registrar.register::<S>();
    }
}

impl UiStateSet for () {
    const PERMISSIONS: crate::UiPermissionTable = crate::UiPermissionTable::EMPTY;

    fn register_all<R: UiStateRegistrar>(_registrar: &mut R) {}
}

impl<T0: UiStateSet> UiStateSet for (T0,) {
    const PERMISSIONS: crate::UiPermissionTable = T0::PERMISSIONS;

    fn register_all<R: UiStateRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
    }
}

impl<T0: UiStateSet, T1: UiStateSet> UiStateSet for (T0, T1) {
    const PERMISSIONS: crate::UiPermissionTable = T0::PERMISSIONS.with_table(T1::PERMISSIONS);

    fn register_all<R: UiStateRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
    }
}

impl<T0: UiStateSet, T1: UiStateSet, T2: UiStateSet> UiStateSet for (T0, T1, T2) {
    const PERMISSIONS: crate::UiPermissionTable = T0::PERMISSIONS
        .with_table(T1::PERMISSIONS)
        .with_table(T2::PERMISSIONS);

    fn register_all<R: UiStateRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
        T2::register_all(registrar);
    }
}

impl<T0: UiStateSet, T1: UiStateSet, T2: UiStateSet, T3: UiStateSet> UiStateSet
    for (T0, T1, T2, T3)
{
    const PERMISSIONS: crate::UiPermissionTable = T0::PERMISSIONS
        .with_table(T1::PERMISSIONS)
        .with_table(T2::PERMISSIONS)
        .with_table(T3::PERMISSIONS);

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
    const PERMISSIONS: crate::UiPermissionTable = T0::PERMISSIONS
        .with_table(T1::PERMISSIONS)
        .with_table(T2::PERMISSIONS)
        .with_table(T3::PERMISSIONS)
        .with_table(T4::PERMISSIONS);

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
    const PERMISSIONS: crate::UiPermissionTable = T0::PERMISSIONS
        .with_table(T1::PERMISSIONS)
        .with_table(T2::PERMISSIONS)
        .with_table(T3::PERMISSIONS)
        .with_table(T4::PERMISSIONS)
        .with_table(T5::PERMISSIONS);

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
    const PERMISSIONS: crate::UiPermissionTable = T0::PERMISSIONS
        .with_table(T1::PERMISSIONS)
        .with_table(T2::PERMISSIONS)
        .with_table(T3::PERMISSIONS)
        .with_table(T4::PERMISSIONS)
        .with_table(T5::PERMISSIONS)
        .with_table(T6::PERMISSIONS);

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
    const PERMISSIONS: crate::UiPermissionTable = T0::PERMISSIONS
        .with_table(T1::PERMISSIONS)
        .with_table(T2::PERMISSIONS)
        .with_table(T3::PERMISSIONS)
        .with_table(T4::PERMISSIONS)
        .with_table(T5::PERMISSIONS)
        .with_table(T6::PERMISSIONS)
        .with_table(T7::PERMISSIONS);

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
    const PERMISSIONS: crate::UiPermissionTable = T0::PERMISSIONS
        .with_table(T1::PERMISSIONS)
        .with_table(T2::PERMISSIONS)
        .with_table(T3::PERMISSIONS)
        .with_table(T4::PERMISSIONS)
        .with_table(T5::PERMISSIONS)
        .with_table(T6::PERMISSIONS)
        .with_table(T7::PERMISSIONS)
        .with_table(T8::PERMISSIONS);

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

#[cfg(test)]
mod tests {
    use super::*;
    use rkyv::rancor::Error as RkyvError;

    #[vmux_api::ui_state_patch(Default)]
    struct TestPatch {
        number: Option<u32>,
        text: Option<String>,
    }

    #[test]
    fn derives_typed_patch_access() {
        let number = TestPatch::from(5u32);
        let text = TestPatch::from(String::from("ready"));
        assert_eq!(<TestPatch as UiStatePatch<u32>>::payload(&number), Some(&5),);
        let text = <TestPatch as UiStatePatch<String>>::payload(&text);
        assert_eq!(text.map(String::as_str), Some("ready"));
    }

    #[vmux_api::ui_state(Default)]
    struct TestSnapshot {
        value: u32,
    }

    #[vmux_api::ui_state_patch(Default)]
    struct TestProjectedPatch {
        value: Option<u32>,
        text: Option<String>,
    }

    #[vmux_api::ui_state(Default, Eq, patch = TestProjectedPatch)]
    struct TestProjectedState {
        value: u32,
        text: String,
    }

    impl UiStateProjection<TestProjectedPatch> for TestProjectedState {
        fn apply(&mut self, patch: TestProjectedPatch) {
            if let Some(value) = patch.value {
                self.value = value;
            }
            if let Some(text) = patch.text {
                self.text = text;
            }
        }

        fn retain(&mut self) {
            self.text.clear();
        }
    }

    #[test]
    fn derives_snapshot_state_without_patch_fields() {
        fn assert_state<T: UiState>() {}
        assert_state::<TestSnapshot>();
        assert_eq!(TestSnapshot::default().value, 0);
        let state = TestSnapshot::from_updates(None, vec![TestSnapshot { value: 9 }]);
        assert_eq!(state.value, 9);
        assert_eq!(state.retained().map(|state| state.value), Some(9));
    }

    #[vmux_api::ui_state(Default, Eq)]
    struct TestAutoDiffState {
        payload: Vec<String>,
        counter: u32,
        selected: Option<String>,
    }

    #[test]
    fn projected_state_retains_fields_between_update_batches() {
        let state = TestProjectedState::from_updates(None, vec![7u32.into()]);
        let state =
            TestProjectedState::from_updates(Some(state), vec![String::from("ready").into()]);

        assert_eq!(state.value, 7);
        assert_eq!(state.text, "ready");

        let state = TestProjectedState::from_updates(Some(state), vec![9u32.into()]);
        assert_eq!(state.value, 9);
        assert!(state.text.is_empty());
    }

    #[test]
    fn auto_diff_state_emits_compact_field_delta_and_round_trips() {
        const {
            assert!(TestAutoDiffState::AUTO_DIFF);
        }
        let payload: Vec<String> = (0..128)
            .map(|index| format!("item-{index:04}-{}", "x".repeat(80)))
            .collect();
        let initial = TestAutoDiffState {
            payload,
            counter: 1,
            selected: Some("first".to_string()),
        };
        assert_eq!(initial.diff_from(&initial), None);

        let full_snapshot =
            UiStateFrame::<TestAutoDiffState, <TestAutoDiffState as UiState>::Update>::Snapshot(
                initial.clone(),
            );
        let snapshot_bytes = rkyv::to_bytes::<RkyvError>(&full_snapshot).unwrap();
        assert!(snapshot_bytes.len() > 10_000);

        let updated = TestAutoDiffState {
            counter: 2,
            ..initial.clone()
        };
        let patch = updated.diff_from(&initial).expect("counter changed");
        assert!(patch.payload.is_none());
        assert_eq!(patch.counter, Some(2));
        assert!(patch.selected.is_none());

        let delta_frame =
            UiStateFrame::<TestAutoDiffState, <TestAutoDiffState as UiState>::Update>::Updates(
                vec![patch.clone()],
            );
        let delta_bytes = rkyv::to_bytes::<RkyvError>(&delta_frame).unwrap();
        assert!(
            delta_bytes.len() < 128,
            "expected delta patch < 128 bytes, got {} bytes",
            delta_bytes.len()
        );

        let decoded = rkyv::from_bytes::<
            UiStateFrame<TestAutoDiffState, <TestAutoDiffState as UiState>::Update>,
            RkyvError,
        >(&delta_bytes)
        .unwrap();
        let UiStateFrame::Updates(updates) = decoded else {
            panic!("expected updates frame");
        };
        let reconstructed = TestAutoDiffState::from_updates(Some(initial.clone()), updates);
        assert_eq!(reconstructed, updated);

        let cleared = TestAutoDiffState {
            selected: None,
            ..updated.clone()
        };
        let clear_patch = cleared.diff_from(&updated).expect("selected cleared");
        assert_eq!(clear_patch.selected, Some(None));
        assert!(clear_patch.payload.is_none());
        assert!(clear_patch.counter.is_none());

        let clear_json = serde_json::to_string(&clear_patch).unwrap();
        assert_eq!(clear_json, r#"{"selected":null}"#);
        let decoded_clear: TestAutoDiffStateAutoPatch = serde_json::from_str(&clear_json).unwrap();
        assert_eq!(decoded_clear, clear_patch);
        let reconstructed_cleared =
            TestAutoDiffState::from_updates(Some(updated), vec![decoded_clear]);
        assert_eq!(reconstructed_cleared, cleared);
    }
}
