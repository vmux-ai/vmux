use bevy::prelude::*;
use serde_json::{Map, Value};

use crate::protocol::{ApiRequest, ExtensionApiError};

use super::access::AccessSet;
use super::bridge::BridgeAuthorization;
use super::capability::CapabilityMatrix;
use super::{DrainBridgeSet, SyncWindowsSet};

pub(crate) struct ExtensionMethodPlugin;

impl Plugin for ExtensionMethodPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                ExtensionApiSet::Ingress,
                ExtensionApiSet::IngressFlush,
                ExtensionApiSet::Decode,
                ExtensionApiSet::DecodeFlush,
                ExtensionApiSet::Handle,
                ExtensionApiSet::HandleFlush,
                ExtensionApiSet::Reply,
            )
                .chain()
                .in_set(DrainBridgeSet)
                .after(AccessSet)
                .after(SyncWindowsSet),
        )
        .add_systems(Update, ApplyDeferred.in_set(ExtensionApiSet::IngressFlush))
        .add_systems(Update, decode.in_set(ExtensionApiSet::Decode))
        .add_systems(Update, ApplyDeferred.in_set(ExtensionApiSet::DecodeFlush))
        .add_systems(Update, ApplyDeferred.in_set(ExtensionApiSet::HandleFlush));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) enum ExtensionApiSet {
    Ingress,
    IngressFlush,
    Decode,
    DecodeFlush,
    Handle,
    HandleFlush,
    Reply,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct ExtensionRequest {
    pub(crate) extension_id: String,
    pub(crate) session_id: u64,
    pub(crate) request: ApiRequest,
    pub(crate) authorization: BridgeAuthorization,
    pub(crate) conformance_enabled: bool,
    pub(crate) send_to_bridge: bool,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct ExtensionResponse(pub(crate) Result<Value, ExtensionApiError>);

pub trait ExtensionMethod: Component + serde::de::DeserializeOwned {
    const NAMESPACE: &'static str;
    const METHOD: &'static str;
    const POSITIONAL_FIELDS: &'static [&'static str] = &[];
    const INVALID_ARGUMENT_CODE: &'static str = "invalid_arguments";
}

#[derive(Clone, Copy)]
pub struct ExtensionMethodRegistration {
    pub namespace: &'static str,
    pub method: &'static str,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    decode: fn(Entity, &Value, &mut Commands),
}

impl ExtensionMethodRegistration {
    pub const fn of<T: ExtensionMethod>() -> Self {
        Self {
            namespace: T::NAMESPACE,
            method: T::METHOD,
            decode: <T as ExtensionMethodDispatch>::dispatch,
        }
    }
}

inventory::collect!(ExtensionMethodRegistration);

trait ExtensionMethodDispatch {
    fn dispatch(entity: Entity, arguments: &Value, commands: &mut Commands);
}

impl<T: ExtensionMethod> ExtensionMethodDispatch for T {
    fn dispatch(entity: Entity, arguments: &Value, commands: &mut Commands) {
        let normalized = if T::POSITIONAL_FIELDS.is_empty() {
            let candidate = match arguments {
                Value::Array(items) => items.first(),
                other => Some(other),
            };
            match candidate {
                None | Some(Value::Null) => Value::Object(Map::new()),
                Some(Value::Object(map)) => Value::Object(map.clone()),
                Some(_) => {
                    commands
                        .entity(entity)
                        .insert(ExtensionResponse(Err(ExtensionApiError::new(
                            T::INVALID_ARGUMENT_CODE,
                            "options argument must be an object",
                        ))));
                    return;
                }
            }
        } else {
            let mut map = Map::with_capacity(T::POSITIONAL_FIELDS.len());
            match arguments {
                Value::Array(items) => {
                    for (index, field) in T::POSITIONAL_FIELDS.iter().enumerate() {
                        if let Some(value) = items.get(index) {
                            map.insert((*field).to_string(), value.clone());
                        }
                    }
                }
                value if !value.is_null() => {
                    if let Some(field) = T::POSITIONAL_FIELDS.first() {
                        map.insert((*field).to_string(), value.clone());
                    }
                }
                _ => {}
            }
            Value::Object(map)
        };
        match serde_json::from_value::<T>(normalized) {
            Ok(parsed) => {
                commands.entity(entity).insert(parsed);
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(ExtensionResponse(Err(ExtensionApiError::new(
                        T::INVALID_ARGUMENT_CODE,
                        error.to_string(),
                    ))));
            }
        }
    }
}

fn decode(
    requests: Query<
        (Entity, &ExtensionRequest),
        (Added<ExtensionRequest>, Without<ExtensionResponse>),
    >,
    matrix: Option<Single<&CapabilityMatrix>>,
    mut commands: Commands,
) {
    for (entity, pending) in &requests {
        let request = &pending.request;
        if let Some(registration) = inventory::iter::<ExtensionMethodRegistration>
            .into_iter()
            .find(|entry| entry.namespace == request.namespace && entry.method == request.method)
        {
            (registration.decode)(entity, &request.arguments, &mut commands);
            continue;
        }
        let error = if request.namespace == super::broker::CONFORMANCE_NAMESPACE {
            ExtensionApiError::new("unsupported_api", "reserved conformance API is disabled")
        } else if let Some(matrix) = matrix.as_deref() {
            super::broker::CapabilityFallback(matrix).error(request)
        } else {
            ExtensionApiError::new(
                "unsupported_api",
                format!("{}.{} is not supported", request.namespace, request.method),
            )
        };
        commands
            .entity(entity)
            .insert(ExtensionResponse(Err(error)));
    }
}
