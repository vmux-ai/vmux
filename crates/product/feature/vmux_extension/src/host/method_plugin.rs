use std::marker::PhantomData;

use bevy::prelude::*;
use serde_json::{Map, Value};

use crate::protocol::ExtensionApiError;

use super::method::{
    ExtensionApiSet, ExtensionMethod, ExtensionMethodRegistration, ExtensionRequest,
    ExtensionResponse,
};

pub struct ExtensionMethodPlugin<T: ExtensionMethod>(PhantomData<fn() -> T>);

impl<T: ExtensionMethod> Default for ExtensionMethodPlugin<T> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<T: ExtensionMethod> Plugin for ExtensionMethodPlugin<T> {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        let registration = T::REGISTRATION;
        let already_registered = app
            .world_mut()
            .query::<&ExtensionMethodRegistration>()
            .iter(app.world())
            .any(|entry| *entry == registration);
        if !already_registered {
            app.world_mut().spawn(registration);
            app.add_systems(
                Update,
                decode::<T>
                    .in_set(ExtensionApiSet::Decode)
                    .run_if(any_with_component::<ExtensionRequest>),
            );
        }
    }
}

fn decode<T: ExtensionMethod>(
    requests: Query<
        (Entity, &ExtensionRequest),
        (Added<ExtensionRequest>, Without<ExtensionResponse>),
    >,
    mut commands: Commands,
) {
    for (entity, pending) in &requests {
        let request = &pending.request;
        if request.namespace != T::NAMESPACE || request.method != T::METHOD {
            continue;
        }
        let normalized = if T::POSITIONAL_FIELDS.is_empty() {
            let candidate = match &request.arguments {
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
                    continue;
                }
            }
        } else {
            let mut map = Map::with_capacity(T::POSITIONAL_FIELDS.len());
            match &request.arguments {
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
