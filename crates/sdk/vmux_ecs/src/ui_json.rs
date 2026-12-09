use std::collections::HashMap;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Commands, Entity, EntityEvent, IntoScheduleConfigs, Message, MessageReader, MessageWriter, On,
    Res, Resource,
};
use rkyv::api::high::HighSerializer;
use rkyv::bytecheck::CheckBytes;
use rkyv::ser::allocator::ArenaHandle;
use rkyv::util::AlignedVec;
use serde::Serialize;
use serde::de::DeserializeOwned;
use vmux_api::{
    BinEvent, PageReady, UiEvent as UiEventContract, UiEventJsonRegistrar, UiEventJsonSet,
    UiState as UiStateContract, UiStateFrame, UiStateJsonRegistrar, UiStateJsonSet,
};

use crate::ui::{UiEmitEvent, UiEmitEventOps, UiEmitReceipt, UiIpcSet, UiReceiveRaw};
use crate::ui_state::UiPlugin;

#[derive(Clone, Debug, EntityEvent)]
pub struct UiJsonEmit {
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

#[derive(Message, Clone, Debug)]
pub struct UiJsonReceive {
    pub page: Entity,
    pub id: String,
    pub payload: String,
    pub page_url: String,
    pub generation: u64,
    pub navigation_revision: u64,
    pub ipc_epoch: u64,
}

type JsonEventDecoder = fn(&UiJsonReceive) -> Option<UiReceiveRaw>;

#[derive(Resource, Default)]
struct UiJsonEventDecoders(HashMap<&'static str, JsonEventDecoder>);

#[derive(Resource, Default)]
struct UiJsonBridgeInstalled;

#[derive(Serialize)]
struct UiJsonEnvelope<'a, S, U> {
    id: &'a str,
    version: u16,
    #[serde(flatten)]
    frame: &'a UiStateFrame<S, U>,
}

pub struct UiJsonBridgePlugin<States = (), Events = ()> {
    states: PhantomData<fn() -> States>,
    events: PhantomData<fn() -> Events>,
}

impl<States, Events> Default for UiJsonBridgePlugin<States, Events> {
    fn default() -> Self {
        Self {
            states: PhantomData,
            events: PhantomData,
        }
    }
}

impl<States: UiStateJsonSet, Events: UiEventJsonSet> Plugin for UiJsonBridgePlugin<States, Events> {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<States, Events>::default());
        if !app.world().contains_resource::<UiJsonBridgeInstalled>() {
            app.init_resource::<UiJsonBridgeInstalled>()
                .init_resource::<UiJsonEventDecoders>()
                .add_message::<UiJsonReceive>()
                .add_systems(Update, decode_json_receives.before(UiIpcSet::Dispatch));
        }
        let mut state_registrar = JsonStateRegistrar(app);
        States::register_all_json(&mut state_registrar);
        let mut event_registrar = JsonEventRegistrar(app);
        Events::register_all_json(&mut event_registrar);
    }

    fn is_unique(&self) -> bool {
        false
    }
}

struct JsonStateRegistrar<'a>(&'a mut App);

impl UiStateJsonRegistrar for JsonStateRegistrar<'_> {
    fn register_json<S>(&mut self)
    where
        S: UiStateContract + Serialize,
        S::Update: Serialize,
        UiStateFrame<S, S::Update>: for<'a> rkyv::Serialize<
                HighSerializer<AlignedVec, ArenaHandle<'a>, rkyv::rancor::Error>,
            >,
    {
        self.0.add_observer(emit_state_json::<S>);
    }
}

struct JsonEventRegistrar<'a>(&'a mut App);

impl UiEventJsonRegistrar for JsonEventRegistrar<'_> {
    fn register_json<E>(&mut self)
    where
        E: UiEventContract
            + DeserializeOwned
            + rkyv::Archive
            + for<'a> rkyv::Serialize<
                HighSerializer<AlignedVec, ArenaHandle<'a>, rkyv::rancor::Error>,
            > + Send
            + Sync
            + 'static,
        E::Archived: rkyv::Deserialize<E, rkyv::api::high::HighDeserializer<rkyv::rancor::Error>>
            + for<'a> CheckBytes<rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>>,
    {
        let mut decoders = self.0.world_mut().resource_mut::<UiJsonEventDecoders>();
        decoders.0.entry(E::id()).or_insert(|input| {
            let parsed = match serde_json::from_str::<E>(&input.payload) {
                Ok(value) => value,
                Err(_) if matches!(input.payload.trim(), "" | "{}") => {
                    serde_json::from_str::<E>("null").ok()?
                }
                Err(_) => return None,
            };
            Some(UiReceiveRaw::from_event(
                input.page,
                input.page_url.clone(),
                (input.generation, input.navigation_revision, input.ipc_epoch),
                &parsed,
            ))
        });
    }
}

fn emit_state_json<S>(trigger: On<UiEmitEvent>, mut commands: Commands)
where
    S: UiStateContract + Serialize,
    S::Update: Serialize,
{
    let event = trigger.event();
    if event.id != S::id() {
        return;
    }
    let Some(typed) = UiEmitEventOps(event).typed_payload() else {
        return;
    };
    let Some(frame) = typed.downcast_ref::<UiStateFrame<S, S::Update>>() else {
        return;
    };
    let Ok(json) = serde_json::to_string(&UiJsonEnvelope {
        id: S::id(),
        version: S::VERSION,
        frame,
    }) else {
        return;
    };
    commands.trigger(UiJsonEmit {
        target: event.target,
        id: event.id,
        version: S::VERSION,
        permission: event.permission,
        json,
        generation: event.generation,
        navigation_revision: event.navigation_revision,
        ipc_epoch: event.ipc_epoch,
        receipt: event.receipt.clone(),
    });
}

fn decode_json_receives(
    mut incoming: MessageReader<UiJsonReceive>,
    decoders: Res<UiJsonEventDecoders>,
    mut raw: MessageWriter<UiReceiveRaw>,
) {
    for message in incoming.read() {
        if message.id == PageReady::id() {
            raw.write(UiReceiveRaw::from_event(
                message.page,
                message.page_url.clone(),
                (
                    message.generation,
                    message.navigation_revision,
                    message.ipc_epoch,
                ),
                &PageReady,
            ));
            continue;
        }
        if let Some(decode) = decoders.0.get(message.id.as_str())
            && let Some(converted) = decode(message)
        {
            raw.write(converted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{UiEvent, UiSurface};
    use crate::ui_state::UiStateWriter;
    use bevy_ecs::prelude::ResMut;
    use bevy_ecs::system::RunSystemOnce;

    #[vmux_api::ui_state(Default, Eq)]
    struct CounterJsonUiState {
        count: i32,
    }

    #[vmux_api::ui_event(Eq)]
    struct AddDeltaEvent {
        delta: i32,
    }

    #[vmux_api::ui_event(Eq)]
    struct ResetEvent;

    #[derive(Resource, Default)]
    struct EmittedJson(Vec<String>);

    #[derive(Resource, Default)]
    struct ReceivedDeltas(Vec<i32>);

    #[derive(Resource, Default)]
    struct ResetCount(usize);

    fn capture_json(trigger: On<UiJsonEmit>, mut log: ResMut<EmittedJson>) {
        trigger.event().receipt.mark_delivered();
        log.0.push(trigger.event().json.clone());
    }

    fn record_delta(trigger: On<UiEvent<AddDeltaEvent>>, mut log: ResMut<ReceivedDeltas>) {
        log.0.push(trigger.event().delta);
    }

    fn record_reset(_: On<UiEvent<ResetEvent>>, mut count: ResMut<ResetCount>) {
        count.0 += 1;
    }

    #[test]
    fn host_ui_state_serializes_to_json_envelope_and_js_ui_event_dispatches_to_host() {
        let mut app = App::new();
        app.add_plugins(UiJsonBridgePlugin::<
            CounterJsonUiState,
            (AddDeltaEvent, ResetEvent),
        >::default())
            .init_resource::<EmittedJson>()
            .init_resource::<ReceivedDeltas>()
            .init_resource::<ResetCount>()
            .add_observer(capture_json)
            .add_observer(record_delta)
            .add_observer(record_reset);
        let page = app
            .world_mut()
            .spawn(UiSurface::new(
                "http://127.0.0.1:3030/",
                "JS App",
                &[
                    CounterJsonUiState::PERMISSION,
                    AddDeltaEvent::PERMISSION,
                    ResetEvent::PERMISSION,
                    PageReady::PERMISSION,
                ],
            ))
            .id();

        app.world_mut()
            .run_system_once(move |mut writer: UiStateWriter<CounterJsonUiState>| {
                writer.push(page, CounterJsonUiState { count: 7 });
            })
            .unwrap();
        app.update();

        let emitted = &app.world().resource::<EmittedJson>().0;
        assert_eq!(emitted.len(), 1);
        let parsed: serde_json::Value = serde_json::from_str(&emitted[0]).unwrap();
        assert_eq!(parsed["id"], CounterJsonUiState::id());
        assert_eq!(parsed["version"], 1);
        assert_eq!(parsed["kind"], "snapshot");
        assert_eq!(parsed["payload"]["count"], 7);

        app.world_mut().write_message(UiJsonReceive {
            page,
            id: AddDeltaEvent::id().to_string(),
            payload: r#"{"delta":5}"#.to_string(),
            page_url: "http://127.0.0.1:3030/".to_string(),
            generation: 1,
            navigation_revision: 1,
            ipc_epoch: 1,
        });
        app.world_mut().write_message(UiJsonReceive {
            page,
            id: AddDeltaEvent::id().to_string(),
            payload: r#"{"delta":99}"#.to_string(),
            page_url: "https://evil.example/".to_string(),
            generation: 1,
            navigation_revision: 1,
            ipc_epoch: 1,
        });
        app.update();
        assert_eq!(app.world().resource::<ReceivedDeltas>().0, vec![5]);

        app.world_mut().write_message(UiJsonReceive {
            page,
            id: ResetEvent::id().to_string(),
            payload: "{}".to_string(),
            page_url: "http://127.0.0.1:3030/".to_string(),
            generation: 1,
            navigation_revision: 1,
            ipc_epoch: 1,
        });
        app.update();
        assert_eq!(app.world().resource::<ResetCount>().0, 1);

        app.world_mut().write_message(UiJsonReceive {
            page,
            id: PageReady::id().to_string(),
            payload: "{}".to_string(),
            page_url: "http://127.0.0.1:3030/".to_string(),
            generation: 1,
            navigation_revision: 1,
            ipc_epoch: 1,
        });
        app.update();
        assert_eq!(app.world().resource::<EmittedJson>().0.len(), 2);
    }
}
