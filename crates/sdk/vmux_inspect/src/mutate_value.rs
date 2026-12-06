use std::any::TypeId;
use std::sync::Arc;

use bevy_ecs::prelude::*;
use bevy_reflect::{
    PartialReflect, ReflectMut,
    enums::{Enum, VariantType},
};
use serde_json::Value;
use vmux_api::inspect::{MutationActor, MutationRecord, TraceBoundary};

use crate::TraceRecordRequest;
use crate::redaction::RedactionRegistry;
use crate::trace::TraceAuditRequest;

pub const INSPECT_MUTATE_PERMISSION: &str = "inspect.mutate";

pub const fn mutation_build_enabled() -> bool {
    cfg!(debug_assertions)
}

#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MutationPolicy {
    pub build_enabled: bool,
    pub session_unlocked: bool,
}

impl Default for MutationPolicy {
    fn default() -> Self {
        Self {
            build_enabled: mutation_build_enabled(),
            session_unlocked: false,
        }
    }
}

#[derive(Component, Clone, Debug)]
pub struct MutationRollbackEntry {
    pub record: MutationRecord,
    pub component_type_id: TypeId,
    pub previous_value: Arc<dyn PartialReflect>,
}

#[derive(Message, Clone, Debug)]
pub struct InspectMutationUnlockRequest {
    pub correlation_id: u64,
    pub unlocked: bool,
    pub actor: MutationActor,
}

#[derive(Message, Clone, Debug)]
pub struct InspectMutationUnlockResponse {
    pub correlation_id: u64,
    pub unlocked: bool,
    pub allowed: bool,
    pub error: Option<String>,
}

#[derive(Message, Clone, Debug)]
pub struct InspectMutateComponentRequest {
    pub correlation_id: u64,
    pub entity: u64,
    pub component_name: String,
    pub field_path: String,
    pub new_value_json: String,
    pub actor: MutationActor,
}

#[derive(Message, Clone, Debug)]
pub struct InspectMutateComponentResponse {
    pub correlation_id: u64,
    pub result: Result<MutationRecord, String>,
}

#[derive(Message, Clone, Debug)]
pub struct InspectRollbackMutationRequest {
    pub correlation_id: u64,
    pub mutation_id: String,
    pub actor: MutationActor,
}

#[derive(Message, Clone, Debug)]
pub struct InspectRollbackMutationResponse {
    pub correlation_id: u64,
    pub mutation_id: String,
    pub result: Result<(), String>,
}

pub(crate) fn audit_message(
    type_name: &str,
    entity: Option<u64>,
    actor: MutationActor,
    summary: String,
) -> TraceAuditRequest {
    let actor_label = match actor {
        MutationActor::Human => "Human",
        MutationActor::Agent => "Agent",
    };
    TraceAuditRequest(TraceRecordRequest {
        boundary: TraceBoundary::InspectorMutation,
        type_name: type_name.to_string(),
        summary: format!("[{actor_label}] {summary}"),
        entity,
        correlation_id: None,
        producer: format!("Inspector({actor_label})"),
        consumer: "MutationProbePlugin".to_string(),
        byte_size: summary.len() as u64,
    })
}

pub(crate) fn navigate_field<'a>(
    mut current: &'a mut dyn PartialReflect,
    path: &str,
    redaction: &RedactionRegistry,
) -> Result<&'a mut dyn PartialReflect, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Ok(current);
    }
    for segment in trimmed.split('.') {
        if redaction.is_field_redacted(segment) {
            return Err(format!("refusing to mutate redacted field '{segment}'"));
        }
        current = match current.reflect_mut() {
            ReflectMut::Struct(item) => item
                .field_mut(segment)
                .ok_or_else(|| format!("field '{segment}' not found"))?,
            ReflectMut::TupleStruct(item) => {
                let idx = segment
                    .parse::<usize>()
                    .map_err(|_| format!("invalid tuple index '{segment}'"))?;
                item.field_mut(idx)
                    .ok_or_else(|| format!("tuple index {idx} out of bounds"))?
            }
            _ => {
                return Err(format!(
                    "cannot traverse field '{segment}' on non-struct value"
                ));
            }
        };
    }
    Ok(current)
}

pub(crate) fn apply_json_value(
    target: &mut dyn PartialReflect,
    json: &Value,
    redaction: &RedactionRegistry,
) -> Result<(), String> {
    match target.reflect_mut() {
        ReflectMut::Struct(item) => {
            let obj = json
                .as_object()
                .ok_or_else(|| "expected JSON object for struct component".to_string())?;
            for (key, value) in obj {
                if redaction.is_field_redacted(key) {
                    return Err(format!("refusing to mutate redacted field '{key}'"));
                }
                let field = item
                    .field_mut(key)
                    .ok_or_else(|| format!("unknown struct field '{key}'"))?;
                apply_json_value(field, value, redaction)?;
            }
            Ok(())
        }
        ReflectMut::TupleStruct(item) => {
            if item.field_len() == 1
                && !json.is_array()
                && let Some(inner) = item.field_mut(0)
            {
                return apply_json_value(inner, json, redaction);
            }
            let arr = json
                .as_array()
                .ok_or_else(|| "expected JSON array for tuple struct".to_string())?;
            if arr.len() != item.field_len() {
                return Err(format!(
                    "tuple length mismatch: expected {}, got {}",
                    item.field_len(),
                    arr.len()
                ));
            }
            for (index, val) in arr.iter().enumerate() {
                if let Some(field) = item.field_mut(index) {
                    apply_json_value(field, val, redaction)?;
                }
            }
            Ok(())
        }
        ReflectMut::Enum(item) => apply_json_enum(item, json, redaction),
        ReflectMut::Opaque(item) => apply_json_opaque(item, json),
        _ => Err(format!(
            "unsupported reflected mutation target: {}",
            target.reflect_type_path()
        )),
    }
}

fn apply_json_enum(
    item: &mut dyn Enum,
    json: &Value,
    redaction: &RedactionRegistry,
) -> Result<(), String> {
    match item.variant_type() {
        VariantType::Struct => {
            let obj = json
                .as_object()
                .and_then(|map| map.get(item.variant_name()))
                .and_then(Value::as_object)
                .ok_or_else(|| "expected matching enum struct variant JSON".to_string())?;
            for (key, value) in obj {
                if redaction.is_field_redacted(key) {
                    return Err(format!("refusing to mutate redacted field '{key}'"));
                }
                let field = item
                    .field_mut(key)
                    .ok_or_else(|| format!("unknown variant field '{key}'"))?;
                apply_json_value(field, value, redaction)?;
            }
            Ok(())
        }
        _ => Err("switching enum variants is not supported in live field edits".to_string()),
    }
}

fn apply_json_opaque(item: &mut dyn PartialReflect, json: &Value) -> Result<(), String> {
    if let Some(slot) = item.try_downcast_mut::<bool>() {
        *slot = json
            .as_bool()
            .ok_or_else(|| "expected boolean".to_string())?;
        return Ok(());
    }
    if let Some(slot) = item.try_downcast_mut::<String>() {
        *slot = json
            .as_str()
            .ok_or_else(|| "expected string".to_string())?
            .to_string();
        return Ok(());
    }
    if let Some(slot) = item.try_downcast_mut::<i64>() {
        *slot = json.as_i64().ok_or_else(|| "expected i64".to_string())?;
        return Ok(());
    }
    if let Some(slot) = item.try_downcast_mut::<i32>() {
        let raw = json.as_i64().ok_or_else(|| "expected i32".to_string())?;
        *slot = i32::try_from(raw).map_err(|_| "i32 out of range".to_string())?;
        return Ok(());
    }
    if let Some(slot) = item.try_downcast_mut::<u64>() {
        *slot = json.as_u64().ok_or_else(|| "expected u64".to_string())?;
        return Ok(());
    }
    if let Some(slot) = item.try_downcast_mut::<u32>() {
        let raw = json.as_u64().ok_or_else(|| "expected u32".to_string())?;
        *slot = u32::try_from(raw).map_err(|_| "u32 out of range".to_string())?;
        return Ok(());
    }
    if let Some(slot) = item.try_downcast_mut::<usize>() {
        let raw = json.as_u64().ok_or_else(|| "expected usize".to_string())?;
        *slot = usize::try_from(raw).map_err(|_| "usize out of range".to_string())?;
        return Ok(());
    }
    if let Some(slot) = item.try_downcast_mut::<f64>() {
        *slot = json.as_f64().ok_or_else(|| "expected f64".to_string())?;
        return Ok(());
    }
    if let Some(slot) = item.try_downcast_mut::<f32>() {
        let raw = json.as_f64().ok_or_else(|| "expected f32".to_string())?;
        *slot = raw as f32;
        return Ok(());
    }
    Err(format!(
        "unsupported scalar type for mutation: {}",
        item.reflect_type_path()
    ))
}
