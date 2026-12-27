use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{Commands, Entity, EntityEvent, IntoScheduleConfigs, Res};
use serde::de::DeserializeOwned;

use super::js_raw::{IpcEventRawChannel, drain_ipc_events};

#[derive(Debug, EntityEvent)]
pub struct Receive<M: Sync + Send + 'static> {
    #[event_target]
    pub webview: Entity,
    pub payload: M,
}

impl<M> Deref for Receive<M>
where
    M: Sync + Send + 'static,
{
    type Target = M;

    fn deref(&self) -> &Self::Target {
        &self.payload
    }
}

impl<M> DerefMut for Receive<M>
where
    M: Sync + Send + 'static,
{
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.payload
    }
}

pub struct JsEmitEventPlugin<E: DeserializeOwned>(PhantomData<E>);

impl<E: DeserializeOwned + Send + Sync + 'static> Plugin for JsEmitEventPlugin<E> {
    fn build(&self, app: &mut App) {
        app.init_resource::<IpcEventRawChannel>()
            .add_systems(Update, receive_events::<E>.after(drain_ipc_events));
    }
}

impl<E: DeserializeOwned> Default for JsEmitEventPlugin<E> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

fn receive_events<E: DeserializeOwned + Send + Sync + 'static>(
    mut commands: Commands,
    buffer: Res<IpcEventRawChannel>,
) {
    for event in &buffer.0 {
        if let Ok(payload) = serde_json::from_str::<E>(&event.payload) {
            commands.trigger(Receive {
                webview: event.webview,
                payload,
            });
        }
    }
}
