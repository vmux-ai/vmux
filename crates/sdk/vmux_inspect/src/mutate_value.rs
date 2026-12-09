use std::any::TypeId;

use bevy_ecs::prelude::*;
use bevy_reflect::{
    PartialReflect, ReflectMut,
    enums::{Enum, VariantType},
};
use serde_json::Value;
use uuid::Uuid as RawUuid;
use vmux_api::inspect::{MutationActor, MutationRecord, TraceBoundary};
use vmux_ecs::UnixMillis;

use crate::redaction::{RedactionPolicy, RedactionRegistry};
use crate::trace::TraceAuditRequest;
use crate::{RuntimeIdentity, TraceRecordRequest};

pub const INSPECT_MUTATE_PERMISSION: &str = "inspect.mutate";
pub const MUTATION_BUILD_ENABLED: bool = cfg!(debug_assertions);

#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MutationPolicy {
    pub build_enabled: bool,
    pub session_unlocked: bool,
}

impl Default for MutationPolicy {
    fn default() -> Self {
        Self {
            build_enabled: MUTATION_BUILD_ENABLED,
            session_unlocked: false,
        }
    }
}

#[derive(Component, Clone, Debug)]
pub struct MutationRollbackEntry {
    pub record: MutationRecord,
    pub component_type_id: TypeId,
    pub previous_reflect_json: String,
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

#[derive(Clone, Copy)]
pub(crate) struct MutationAudit<'a> {
    pub(crate) type_name: &'a str,
    pub(crate) entity: Option<u64>,
    pub(crate) actor: MutationActor,
}

impl<'a> MutationAudit<'a> {
    pub(crate) fn message(
        type_name: &'a str,
        entity: Option<u64>,
        actor: MutationActor,
        summary: String,
    ) -> TraceAuditRequest {
        Self {
            type_name,
            entity,
            actor,
        }
        .request(summary)
    }

    pub(crate) fn request(self, summary: String) -> TraceAuditRequest {
        let actor_label = match self.actor {
            MutationActor::Human => "Human",
            MutationActor::Agent => "Agent",
        };
        TraceAuditRequest(TraceRecordRequest {
            boundary: TraceBoundary::InspectorMutation,
            type_name: self.type_name.to_string(),
            summary: format!("[{actor_label}] {summary}"),
            entity: self.entity,
            correlation_id: None,
            producer: format!("Inspector({actor_label})"),
            consumer: "MutationProbePlugin".to_string(),
            byte_size: summary.len() as u64,
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ReflectedFieldMutation<'a>(pub(crate) &'a RedactionRegistry);

impl ReflectedFieldMutation<'_> {
    pub(crate) fn navigate<'a>(
        self,
        mut current: &'a mut dyn PartialReflect,
        path: &str,
    ) -> Result<&'a mut dyn PartialReflect, String> {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return Ok(current);
        }
        for segment in trimmed.split('.') {
            if RedactionPolicy(self.0).is_field_redacted(segment) {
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

    pub(crate) fn apply_value(
        self,
        target: &mut dyn PartialReflect,
        json: &Value,
    ) -> Result<(), String> {
        match target.reflect_mut() {
            ReflectMut::Struct(item) => {
                let obj = json
                    .as_object()
                    .ok_or_else(|| "expected JSON object for struct component".to_string())?;
                for (key, value) in obj {
                    if RedactionPolicy(self.0).is_field_redacted(key) {
                        return Err(format!("refusing to mutate redacted field '{key}'"));
                    }
                    let field = item
                        .field_mut(key)
                        .ok_or_else(|| format!("unknown struct field '{key}'"))?;
                    self.apply_value(field, value)?;
                }
                Ok(())
            }
            ReflectMut::TupleStruct(item) => {
                if item.field_len() == 1
                    && !json.is_array()
                    && let Some(inner) = item.field_mut(0)
                {
                    return self.apply_value(inner, json);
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
                        self.apply_value(field, val)?;
                    }
                }
                Ok(())
            }
            ReflectMut::Enum(item) => EnumJsonMutation(self.0).apply(item, json),
            ReflectMut::Opaque(item) => OpaqueJsonValue(json).apply(item),
            _ => Err(format!(
                "unsupported reflected mutation target: {}",
                target.reflect_type_path()
            )),
        }
    }
}

#[derive(Clone, Copy)]
struct EnumJsonMutation<'a>(&'a RedactionRegistry);

impl EnumJsonMutation<'_> {
    fn apply(self, item: &mut dyn Enum, json: &Value) -> Result<(), String> {
        match item.variant_type() {
            VariantType::Struct => {
                let obj = json
                    .as_object()
                    .and_then(|map| map.get(item.variant_name()))
                    .and_then(Value::as_object)
                    .ok_or_else(|| "expected matching enum struct variant JSON".to_string())?;
                for (key, value) in obj {
                    if RedactionPolicy(self.0).is_field_redacted(key) {
                        return Err(format!("refusing to mutate redacted field '{key}'"));
                    }
                    let field = item
                        .field_mut(key)
                        .ok_or_else(|| format!("unknown variant field '{key}'"))?;
                    ReflectedFieldMutation(self.0).apply_value(field, value)?;
                }
                Ok(())
            }
            _ => Err("switching enum variants is not supported in live field edits".to_string()),
        }
    }
}

#[derive(Clone, Copy)]
struct OpaqueJsonValue<'a>(&'a Value);

impl OpaqueJsonValue<'_> {
    fn apply(self, item: &mut dyn PartialReflect) -> Result<(), String> {
        let json = self.0;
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
}

pub(crate) struct RecordMutationCommand {
    pub(crate) entity: u64,
    pub(crate) type_id: TypeId,
    pub(crate) component_name: String,
    pub(crate) short_name: String,
    pub(crate) before_json: String,
    pub(crate) after_json: String,
    pub(crate) actor: MutationActor,
    pub(crate) snapshot_id: String,
    pub(crate) previous_reflect_json: String,
}

impl Command for RecordMutationCommand {
    type Out = Result<MutationRecord, std::convert::Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let runtime_id = world
            .query::<&RuntimeIdentity>()
            .iter(world)
            .next()
            .map_or_else(|| "local".to_string(), |rt| rt.id.clone());
        let raw = RawUuid::new_v4().simple().to_string();
        let mutation_id = format!("mut-{}", raw.get(..8).unwrap_or(&raw));
        let record = MutationRecord {
            mutation_id: mutation_id.clone(),
            runtime_id,
            entity: self.entity,
            component_name: self.component_name,
            short_name: self.short_name,
            before_json: self.before_json,
            after_json: self.after_json,
            actor: self.actor,
            snapshot_id: self.snapshot_id,
            rolled_back: false,
            applied_at_ms: UnixMillis::now().0,
        };
        world.spawn((
            Name::new(format!("Mutation {mutation_id}")),
            MutationRollbackEntry {
                record: record.clone(),
                component_type_id: self.type_id,
                previous_reflect_json: self.previous_reflect_json,
            },
        ));
        Ok(record)
    }
}
