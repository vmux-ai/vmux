pub trait UiState: crate::HostEvent + Clone + Send + Sync + 'static {
    type Update: Clone + Send + Sync + 'static;

    fn from_updates(previous: Option<Self>, updates: Vec<Self::Update>) -> Self;
    fn apply_updates(&mut self, updates: Vec<Self::Update>);
    fn retain(&mut self);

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
}
