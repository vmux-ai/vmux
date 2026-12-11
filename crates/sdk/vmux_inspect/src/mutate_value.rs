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

#[derive(Clone, Copy)]
pub(crate) struct ReflectedFieldGuard<'a>(pub(crate) &'a RedactionRegistry);

impl ReflectedFieldGuard<'_> {
    pub(crate) const MAX_DEPTH: usize = 8;

    pub(crate) fn check_type(self, value: &dyn PartialReflect) -> Result<(), String> {
        let info = value.get_represented_type_info();
        let type_id = info.map(|i| i.type_id());
        let type_path = info.map_or_else(|| value.reflect_type_path(), |i| i.type_path());
        if RedactionPolicy(self.0).is_type_redacted(type_id, type_path) {
            return Err(format!("refusing to mutate redacted type '{type_path}'"));
        }
        Ok(())
    }

    pub(crate) fn navigate<'a>(
        self,
        mut current: &'a mut dyn PartialReflect,
        path: &str,
    ) -> Result<&'a mut dyn PartialReflect, String> {
        self.check_type(current)?;
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return Ok(current);
        }
        for (depth, segment) in trimmed.split('.').enumerate() {
            if depth >= Self::MAX_DEPTH {
                return Err("field path exceeds maximum reflection depth".to_string());
            }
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
            self.check_type(current)?;
        }
        Ok(current)
    }
}

impl ReflectedFieldMutation<'_> {
    pub(crate) fn navigate<'a>(
        self,
        current: &'a mut dyn PartialReflect,
        path: &str,
    ) -> Result<&'a mut dyn PartialReflect, String> {
        ReflectedFieldGuard(self.0).navigate(current, path)
    }

    pub(crate) fn apply_value(
        self,
        target: &mut dyn PartialReflect,
        json: &Value,
    ) -> Result<(), String> {
        self.apply_value_depth(target, json, 0)
    }

    fn apply_value_depth(
        self,
        target: &mut dyn PartialReflect,
        json: &Value,
        depth: usize,
    ) -> Result<(), String> {
        if depth >= ReflectedFieldGuard::MAX_DEPTH {
            return Err("mutation value exceeds maximum reflection depth".to_string());
        }
        ReflectedFieldGuard(self.0).check_type(target)?;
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
                    self.apply_value_depth(field, value, depth + 1)?;
                }
                Ok(())
            }
            ReflectMut::TupleStruct(item) => {
                if item.field_len() == 1
                    && !json.is_array()
                    && let Some(inner) = item.field_mut(0)
                {
                    return self.apply_value_depth(inner, json, depth + 1);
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
                        self.apply_value_depth(field, val, depth + 1)?;
                    }
                }
                Ok(())
            }
            ReflectMut::Enum(item) => EnumJsonMutation(self.0).apply(item, json, depth + 1),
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
    fn apply(self, item: &mut dyn Enum, json: &Value, depth: usize) -> Result<(), String> {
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
                    ReflectedFieldMutation(self.0).apply_value_depth(field, value, depth)?;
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
            let raw = json.as_f64().ok_or_else(|| "expected f64".to_string())?;
            if !raw.is_finite() {
                return Err("f64 out of range".to_string());
            }
            *slot = raw;
            return Ok(());
        }
        if let Some(slot) = item.try_downcast_mut::<f32>() {
            let raw = json.as_f64().ok_or_else(|| "expected f32".to_string())?;
            let narrowed = raw as f32;
            if !narrowed.is_finite() {
                return Err("f32 out of range".to_string());
            }
            *slot = narrowed;
            return Ok(());
        }
        Err(format!(
            "unsupported scalar type for mutation: {}",
            item.reflect_type_path()
        ))
    }
}

pub(crate) struct PrevalidateMutateCommand(pub(crate) crate::InspectMutateComponentRequest);

impl Command for PrevalidateMutateCommand {
    type Out = Result<(), String>;

    fn apply(self, world: &mut World) -> Self::Out {
        let req = self.0;
        let _: Value = serde_json::from_str(&req.new_value_json)
            .map_err(|error| format!("invalid JSON payload: {error}"))?;
        let entity = Entity::try_from_bits(req.entity)
            .ok_or_else(|| format!("invalid entity bits: {}", req.entity))?;
        let redaction = world
            .get_resource::<RedactionRegistry>()
            .cloned()
            .unwrap_or_default();
        let registry = world
            .get_resource::<bevy_ecs::reflect::AppTypeRegistry>()
            .cloned()
            .ok_or_else(|| "AppTypeRegistry is unavailable".to_string())?;
        let (type_id, full_name, short_name) = crate::mutation::ResolveComponentCommand {
            entity,
            requested: req.component_name.clone(),
        }
        .apply(world)?;
        if RedactionPolicy(&redaction).is_type_redacted(Some(type_id), &full_name) {
            return Err(format!(
                "refusing to mutate redacted component {short_name}"
            ));
        }
        let guard = registry.read();
        let reflect_comp = guard
            .get(type_id)
            .and_then(|reg| reg.data::<bevy_ecs::reflect::ReflectComponent>())
            .ok_or_else(|| format!("component {short_name} is not reflected"))?;
        let entity_ref = world
            .get_entity(entity)
            .map_err(|_| format!("entity {} no longer exists", req.entity))?;
        let reflected = reflect_comp
            .reflect(entity_ref)
            .ok_or_else(|| format!("entity {} does not contain {short_name}", req.entity))?;
        let (_, redacted) = crate::reflect::ReflectEncoder::new(&redaction)
            .encode_json(reflected.as_partial_reflect());
        if redacted {
            return Err(format!(
                "refusing to mutate component {short_name} containing redacted fields"
            ));
        }
        Ok(())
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
