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

pub trait UiEvent: BinEvent {}

pub trait UiEventRegistrar {
    fn register<E>(&mut self)
    where
        E: UiEvent + rkyv::Archive + Send + Sync + 'static,
        E::Archived: rkyv::Deserialize<E, rkyv::api::high::HighDeserializer<rkyv::rancor::Error>>
            + for<'a> rkyv::bytecheck::CheckBytes<
                rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>,
            >;
}

pub trait UiEventSet: 'static {
    fn register_all<R: UiEventRegistrar>(registrar: &mut R);
}

pub trait UiEventJsonRegistrar {
    fn register_json<E>(&mut self)
    where
        E: UiEvent
            + serde::de::DeserializeOwned
            + rkyv::Archive
            + for<'a> rkyv::Serialize<
                rkyv::api::high::HighSerializer<
                    rkyv::util::AlignedVec,
                    rkyv::ser::allocator::ArenaHandle<'a>,
                    rkyv::rancor::Error,
                >,
            > + Send
            + Sync
            + 'static,
        E::Archived: rkyv::Deserialize<E, rkyv::api::high::HighDeserializer<rkyv::rancor::Error>>
            + for<'a> rkyv::bytecheck::CheckBytes<
                rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>,
            >;
}

pub trait UiEventJsonSet: UiEventSet {
    fn register_all_json<R: UiEventJsonRegistrar>(registrar: &mut R);
}

impl<E> UiEventJsonSet for E
where
    E: UiEvent
        + serde::de::DeserializeOwned
        + rkyv::Archive
        + for<'a> rkyv::Serialize<
            rkyv::api::high::HighSerializer<
                rkyv::util::AlignedVec,
                rkyv::ser::allocator::ArenaHandle<'a>,
                rkyv::rancor::Error,
            >,
        > + Send
        + Sync
        + 'static,
    E::Archived: rkyv::Deserialize<E, rkyv::api::high::HighDeserializer<rkyv::rancor::Error>>
        + for<'a> rkyv::bytecheck::CheckBytes<rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>>,
{
    fn register_all_json<R: UiEventJsonRegistrar>(registrar: &mut R) {
        registrar.register_json::<E>();
    }
}

impl UiEventJsonSet for () {
    fn register_all_json<R: UiEventJsonRegistrar>(_registrar: &mut R) {}
}

impl<T0: UiEventJsonSet> UiEventJsonSet for (T0,) {
    fn register_all_json<R: UiEventJsonRegistrar>(registrar: &mut R) {
        T0::register_all_json(registrar);
    }
}

impl<T0: UiEventJsonSet, T1: UiEventJsonSet> UiEventJsonSet for (T0, T1) {
    fn register_all_json<R: UiEventJsonRegistrar>(registrar: &mut R) {
        T0::register_all_json(registrar);
        T1::register_all_json(registrar);
    }
}

impl<T0: UiEventJsonSet, T1: UiEventJsonSet, T2: UiEventJsonSet> UiEventJsonSet for (T0, T1, T2) {
    fn register_all_json<R: UiEventJsonRegistrar>(registrar: &mut R) {
        T0::register_all_json(registrar);
        T1::register_all_json(registrar);
        T2::register_all_json(registrar);
    }
}

impl<T0: UiEventJsonSet, T1: UiEventJsonSet, T2: UiEventJsonSet, T3: UiEventJsonSet> UiEventJsonSet
    for (T0, T1, T2, T3)
{
    fn register_all_json<R: UiEventJsonRegistrar>(registrar: &mut R) {
        T0::register_all_json(registrar);
        T1::register_all_json(registrar);
        T2::register_all_json(registrar);
        T3::register_all_json(registrar);
    }
}

impl<
    T0: UiEventJsonSet,
    T1: UiEventJsonSet,
    T2: UiEventJsonSet,
    T3: UiEventJsonSet,
    T4: UiEventJsonSet,
> UiEventJsonSet for (T0, T1, T2, T3, T4)
{
    fn register_all_json<R: UiEventJsonRegistrar>(registrar: &mut R) {
        T0::register_all_json(registrar);
        T1::register_all_json(registrar);
        T2::register_all_json(registrar);
        T3::register_all_json(registrar);
        T4::register_all_json(registrar);
    }
}

impl<
    T0: UiEventJsonSet,
    T1: UiEventJsonSet,
    T2: UiEventJsonSet,
    T3: UiEventJsonSet,
    T4: UiEventJsonSet,
    T5: UiEventJsonSet,
> UiEventJsonSet for (T0, T1, T2, T3, T4, T5)
{
    fn register_all_json<R: UiEventJsonRegistrar>(registrar: &mut R) {
        T0::register_all_json(registrar);
        T1::register_all_json(registrar);
        T2::register_all_json(registrar);
        T3::register_all_json(registrar);
        T4::register_all_json(registrar);
        T5::register_all_json(registrar);
    }
}

impl<E> UiEventSet for E
where
    E: UiEvent + rkyv::Archive + Send + Sync + 'static,
    E::Archived: rkyv::Deserialize<E, rkyv::api::high::HighDeserializer<rkyv::rancor::Error>>
        + for<'a> rkyv::bytecheck::CheckBytes<rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>>,
{
    fn register_all<R: UiEventRegistrar>(registrar: &mut R) {
        registrar.register::<E>();
    }
}

impl UiEventSet for () {
    fn register_all<R: UiEventRegistrar>(_registrar: &mut R) {}
}

impl<T0: UiEventSet> UiEventSet for (T0,) {
    fn register_all<R: UiEventRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
    }
}

impl<T0: UiEventSet, T1: UiEventSet> UiEventSet for (T0, T1) {
    fn register_all<R: UiEventRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
    }
}

impl<T0: UiEventSet, T1: UiEventSet, T2: UiEventSet> UiEventSet for (T0, T1, T2) {
    fn register_all<R: UiEventRegistrar>(registrar: &mut R) {
        T0::register_all(registrar);
        T1::register_all(registrar);
        T2::register_all(registrar);
    }
}

impl<T0: UiEventSet, T1: UiEventSet, T2: UiEventSet, T3: UiEventSet> UiEventSet
    for (T0, T1, T2, T3)
{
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
