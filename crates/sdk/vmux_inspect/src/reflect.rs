use bevy_reflect::{
    PartialReflect, ReflectRef,
    array::Array,
    enums::{Enum, VariantType},
    list::List,
    map::Map as ReflectMap,
    set::Set,
    structs::Struct,
    tuple::Tuple,
    tuple_struct::TupleStruct,
};
use serde_json::{Map, Value};

use crate::redaction::RedactionRegistry;

pub(crate) fn to_json_string(
    value: &dyn PartialReflect,
    redaction: &RedactionRegistry,
) -> (String, bool) {
    let mut had_redaction = false;
    let json = encode(value, redaction, 0, &mut had_redaction);
    let text = serde_json::to_string_pretty(&json).unwrap_or_else(|_| "null".to_string());
    (text, had_redaction)
}

fn encode(
    value: &dyn PartialReflect,
    redaction: &RedactionRegistry,
    depth: usize,
    had_redaction: &mut bool,
) -> Value {
    let type_path = value.reflect_type_path();
    let type_id = value.get_represented_type_info().map(|info| info.type_id());
    if crate::redaction::is_type_redacted(redaction, type_id, type_path) {
        *had_redaction = true;
        return Value::String(crate::redaction::redacted_type_placeholder(type_path));
    }
    if depth >= redaction.max_depth {
        return Value::String(format!("<depth limit: {type_path}>"));
    }
    match value.reflect_ref() {
        ReflectRef::Struct(item) => encode_struct(item, redaction, depth, had_redaction),
        ReflectRef::TupleStruct(item) => encode_tuple_struct(item, redaction, depth, had_redaction),
        ReflectRef::Tuple(item) => encode_tuple(item, redaction, depth, had_redaction),
        ReflectRef::List(item) => encode_list(item, redaction, depth, had_redaction),
        ReflectRef::Array(item) => encode_array(item, redaction, depth, had_redaction),
        ReflectRef::Map(item) => encode_map(item, redaction, depth, had_redaction),
        ReflectRef::Set(item) => encode_set(item, redaction, depth, had_redaction),
        ReflectRef::Enum(item) => encode_enum(item, redaction, depth, had_redaction),
        ReflectRef::Opaque(item) => encode_opaque(item, redaction),
        #[allow(unreachable_patterns)]
        _ => Value::String(format!("<{type_path}>")),
    }
}

fn encode_struct(
    item: &dyn Struct,
    redaction: &RedactionRegistry,
    depth: usize,
    had_redaction: &mut bool,
) -> Value {
    let mut map = Map::new();
    for index in 0..item.field_len() {
        let name = item
            .name_at(index)
            .map(str::to_string)
            .unwrap_or_else(|| index.to_string());
        if crate::redaction::is_field_redacted(redaction, &name) {
            *had_redaction = true;
            map.insert(
                name,
                Value::String(crate::redaction::redacted_field_placeholder()),
            );
            continue;
        }
        if let Some(field) = item.field_at(index) {
            map.insert(name, encode(field, redaction, depth + 1, had_redaction));
        }
    }
    Value::Object(map)
}

fn encode_tuple_struct(
    item: &dyn TupleStruct,
    redaction: &RedactionRegistry,
    depth: usize,
    had_redaction: &mut bool,
) -> Value {
    if item.field_len() == 1
        && let Some(inner) = item.field(0)
    {
        return encode(inner, redaction, depth + 1, had_redaction);
    }
    let mut values = Vec::new();
    for index in 0..item.field_len() {
        if let Some(field) = item.field(index) {
            values.push(encode(field, redaction, depth + 1, had_redaction));
        }
    }
    Value::Array(values)
}

fn encode_tuple(
    item: &dyn Tuple,
    redaction: &RedactionRegistry,
    depth: usize,
    had_redaction: &mut bool,
) -> Value {
    let mut values = Vec::new();
    for index in 0..item.field_len() {
        if let Some(field) = item.field(index) {
            values.push(encode(field, redaction, depth + 1, had_redaction));
        }
    }
    Value::Array(values)
}

fn encode_list(
    item: &dyn List,
    redaction: &RedactionRegistry,
    depth: usize,
    had_redaction: &mut bool,
) -> Value {
    let limit = redaction.max_collection_items;
    let total = item.len();
    let mut values = Vec::with_capacity(total.min(limit));
    for element in item.iter().take(limit) {
        values.push(encode(element, redaction, depth + 1, had_redaction));
    }
    if total > limit {
        values.push(Value::String(format!(
            "… ({} items omitted)",
            total - limit
        )));
    }
    Value::Array(values)
}

fn encode_array(
    item: &dyn Array,
    redaction: &RedactionRegistry,
    depth: usize,
    had_redaction: &mut bool,
) -> Value {
    let limit = redaction.max_collection_items;
    let total = item.len();
    let mut values = Vec::with_capacity(total.min(limit));
    for element in item.iter().take(limit) {
        values.push(encode(element, redaction, depth + 1, had_redaction));
    }
    if total > limit {
        values.push(Value::String(format!(
            "… ({} items omitted)",
            total - limit
        )));
    }
    Value::Array(values)
}

fn encode_map(
    item: &dyn ReflectMap,
    redaction: &RedactionRegistry,
    depth: usize,
    had_redaction: &mut bool,
) -> Value {
    let limit = redaction.max_collection_items;
    let total = item.len();
    let mut map = Map::new();
    for (key, entry) in item.iter().take(limit) {
        let key_value = encode(key, redaction, depth + 1, had_redaction);
        let key_str = match key_value {
            Value::String(text) => text,
            other => other.to_string(),
        };
        if crate::redaction::is_field_redacted(redaction, &key_str) {
            *had_redaction = true;
            map.insert(
                key_str,
                Value::String(crate::redaction::redacted_field_placeholder()),
            );
        } else {
            map.insert(key_str, encode(entry, redaction, depth + 1, had_redaction));
        }
    }
    if total > limit {
        map.insert(
            "__truncated__".to_string(),
            Value::String(format!("{} entries omitted", total - limit)),
        );
    }
    Value::Object(map)
}

fn encode_set(
    item: &dyn Set,
    redaction: &RedactionRegistry,
    depth: usize,
    had_redaction: &mut bool,
) -> Value {
    let limit = redaction.max_collection_items;
    let total = item.len();
    let mut values = Vec::with_capacity(total.min(limit));
    for element in item.iter().take(limit) {
        values.push(encode(element, redaction, depth + 1, had_redaction));
    }
    if total > limit {
        values.push(Value::String(format!(
            "… ({} items omitted)",
            total - limit
        )));
    }
    Value::Array(values)
}

fn encode_enum(
    item: &dyn Enum,
    redaction: &RedactionRegistry,
    depth: usize,
    had_redaction: &mut bool,
) -> Value {
    let variant = item.variant_name().to_string();
    match item.variant_type() {
        VariantType::Unit => Value::String(variant),
        VariantType::Tuple => {
            let mut fields = Vec::new();
            for index in 0..item.field_len() {
                if let Some(field) = item.field_at(index) {
                    fields.push(encode(field, redaction, depth + 1, had_redaction));
                }
            }
            let mut map = Map::new();
            let payload = if fields.len() == 1 {
                fields.remove(0)
            } else {
                Value::Array(fields)
            };
            map.insert(variant, payload);
            Value::Object(map)
        }
        VariantType::Struct => {
            let mut fields = Map::new();
            for index in 0..item.field_len() {
                let name = item
                    .name_at(index)
                    .map(str::to_string)
                    .unwrap_or_else(|| index.to_string());
                if crate::redaction::is_field_redacted(redaction, &name) {
                    *had_redaction = true;
                    fields.insert(
                        name,
                        Value::String(crate::redaction::redacted_field_placeholder()),
                    );
                    continue;
                }
                if let Some(field) = item.field_at(index) {
                    fields.insert(name, encode(field, redaction, depth + 1, had_redaction));
                }
            }
            let mut map = Map::new();
            map.insert(variant, Value::Object(fields));
            Value::Object(map)
        }
    }
}

fn encode_opaque(item: &dyn PartialReflect, redaction: &RedactionRegistry) -> Value {
    if let Some(value) = item.try_downcast_ref::<bool>() {
        return Value::Bool(*value);
    }
    if let Some(value) = item.try_downcast_ref::<String>() {
        return Value::String(crate::redaction::truncate_string(redaction, value));
    }
    if let Some(value) = item.try_downcast_ref::<&str>() {
        return Value::String(crate::redaction::truncate_string(redaction, value));
    }
    if let Some(value) = item.try_downcast_ref::<i64>() {
        return Value::from(*value);
    }
    if let Some(value) = item.try_downcast_ref::<i32>() {
        return Value::from(*value);
    }
    if let Some(value) = item.try_downcast_ref::<i16>() {
        return Value::from(*value);
    }
    if let Some(value) = item.try_downcast_ref::<i8>() {
        return Value::from(*value);
    }
    if let Some(value) = item.try_downcast_ref::<isize>() {
        return Value::from(*value);
    }
    if let Some(value) = item.try_downcast_ref::<u64>() {
        return Value::from(*value);
    }
    if let Some(value) = item.try_downcast_ref::<u32>() {
        return Value::from(*value);
    }
    if let Some(value) = item.try_downcast_ref::<u16>() {
        return Value::from(*value);
    }
    if let Some(value) = item.try_downcast_ref::<u8>() {
        return Value::from(*value);
    }
    if let Some(value) = item.try_downcast_ref::<usize>() {
        return Value::from(*value);
    }
    if let Some(value) = item.try_downcast_ref::<f64>() {
        return serde_json::Number::from_f64(*value)
            .map(Value::Number)
            .unwrap_or_else(|| Value::String(value.to_string()));
    }
    if let Some(value) = item.try_downcast_ref::<f32>() {
        return serde_json::Number::from_f64(f64::from(*value))
            .map(Value::Number)
            .unwrap_or_else(|| Value::String(value.to_string()));
    }
    let debug = format!("{item:?}");
    Value::String(crate::redaction::truncate_string(redaction, &debug))
}
