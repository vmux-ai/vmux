use bevy_reflect::{
    PartialReflect, ReflectRef,
    enums::{Enum, VariantType},
    map::Map as ReflectMap,
    structs::Struct,
    tuple::Tuple,
    tuple_struct::TupleStruct,
};
use serde_json::{Map, Value};

use crate::redaction::{
    REDACTED_FIELD_PLACEHOLDER, RedactedField, RedactedType, RedactedTypePlaceholder,
    RedactionRegistry, TruncatedText,
};

pub(crate) struct ReflectedJson {
    pub(crate) text: String,
    pub(crate) redacted: bool,
}

impl From<(&RedactionRegistry, &dyn PartialReflect)> for ReflectedJson {
    fn from((redaction, value): (&RedactionRegistry, &dyn PartialReflect)) -> Self {
        let mut state = ReflectState {
            redaction,
            had_redaction: false,
        };
        let json = Value::from(ReflectedValue {
            state: &mut state,
            value,
            depth: 0,
        });
        let text = serde_json::to_string_pretty(&json).unwrap_or_else(|_| "null".to_string());
        Self {
            text,
            redacted: state.had_redaction,
        }
    }
}

struct ReflectState<'a> {
    redaction: &'a RedactionRegistry,
    had_redaction: bool,
}

struct ReflectedValue<'a, 'b> {
    state: &'a mut ReflectState<'b>,
    value: &'a dyn PartialReflect,
    depth: usize,
}

impl From<ReflectedValue<'_, '_>> for Value {
    fn from(input: ReflectedValue<'_, '_>) -> Self {
        let type_path = input.value.reflect_type_path();
        let type_id = input
            .value
            .get_represented_type_info()
            .map(|info| info.type_id());
        if bool::from(RedactedType {
            registry: input.state.redaction,
            type_id,
            type_name: type_path,
        }) {
            input.state.had_redaction = true;
            return Value::String(RedactedTypePlaceholder::from(type_path).0);
        }
        if input.depth >= input.state.redaction.max_depth {
            return Value::String(format!("<depth limit: {type_path}>"));
        }
        if let Some(name) = input.value.try_downcast_ref::<bevy_ecs::name::Name>() {
            return Value::String(String::from(TruncatedText {
                registry: input.state.redaction,
                value: name.as_str(),
            }));
        }
        match input.value.reflect_ref() {
            ReflectRef::Struct(item) => Value::from(ReflectedStruct {
                state: input.state,
                item,
                depth: input.depth,
            }),
            ReflectRef::TupleStruct(item) => Value::from(ReflectedTupleStruct {
                state: input.state,
                item,
                depth: input.depth,
            }),
            ReflectRef::Tuple(item) => Value::from(ReflectedTuple {
                state: input.state,
                item,
                depth: input.depth,
            }),
            ReflectRef::List(item) => Value::from(ReflectedSeq {
                state: input.state,
                total: item.len(),
                iter: item.iter(),
                depth: input.depth,
            }),
            ReflectRef::Array(item) => Value::from(ReflectedSeq {
                state: input.state,
                total: item.len(),
                iter: item.iter(),
                depth: input.depth,
            }),
            ReflectRef::Map(item) => Value::from(ReflectedMap {
                state: input.state,
                item,
                depth: input.depth,
            }),
            ReflectRef::Set(item) => Value::from(ReflectedSeq {
                state: input.state,
                total: item.len(),
                iter: item.iter(),
                depth: input.depth,
            }),
            ReflectRef::Enum(item) => Value::from(ReflectedEnum {
                state: input.state,
                item,
                depth: input.depth,
            }),
            ReflectRef::Opaque(item) => Value::from(ReflectedOpaque {
                redaction: input.state.redaction,
                item,
            }),
            #[allow(unreachable_patterns)]
            _ => Value::String(format!("<{type_path}>")),
        }
    }
}

struct ReflectedStruct<'a, 'b> {
    state: &'a mut ReflectState<'b>,
    item: &'a dyn Struct,
    depth: usize,
}

impl From<ReflectedStruct<'_, '_>> for Value {
    fn from(input: ReflectedStruct<'_, '_>) -> Self {
        let mut map = Map::new();
        for index in 0..input.item.field_len() {
            let name = input
                .item
                .name_at(index)
                .map(str::to_string)
                .unwrap_or_else(|| index.to_string());
            if bool::from(RedactedField {
                registry: input.state.redaction,
                field_name: &name,
            }) {
                input.state.had_redaction = true;
                map.insert(name, Value::String(REDACTED_FIELD_PLACEHOLDER.to_string()));
                continue;
            }
            if let Some(field) = input.item.field_at(index) {
                map.insert(
                    name,
                    Value::from(ReflectedValue {
                        state: input.state,
                        value: field,
                        depth: input.depth + 1,
                    }),
                );
            }
        }
        Value::Object(map)
    }
}

struct ReflectedTupleStruct<'a, 'b> {
    state: &'a mut ReflectState<'b>,
    item: &'a dyn TupleStruct,
    depth: usize,
}

impl From<ReflectedTupleStruct<'_, '_>> for Value {
    fn from(input: ReflectedTupleStruct<'_, '_>) -> Self {
        if input.item.field_len() == 1
            && let Some(inner) = input.item.field(0)
        {
            return Value::from(ReflectedValue {
                state: input.state,
                value: inner,
                depth: input.depth + 1,
            });
        }
        let mut values = Vec::new();
        for index in 0..input.item.field_len() {
            if let Some(field) = input.item.field(index) {
                values.push(Value::from(ReflectedValue {
                    state: input.state,
                    value: field,
                    depth: input.depth + 1,
                }));
            }
        }
        Value::Array(values)
    }
}

struct ReflectedTuple<'a, 'b> {
    state: &'a mut ReflectState<'b>,
    item: &'a dyn Tuple,
    depth: usize,
}

impl From<ReflectedTuple<'_, '_>> for Value {
    fn from(input: ReflectedTuple<'_, '_>) -> Self {
        let mut values = Vec::new();
        for index in 0..input.item.field_len() {
            if let Some(field) = input.item.field(index) {
                values.push(Value::from(ReflectedValue {
                    state: input.state,
                    value: field,
                    depth: input.depth + 1,
                }));
            }
        }
        Value::Array(values)
    }
}

struct ReflectedSeq<'a, 'b, I> {
    state: &'a mut ReflectState<'b>,
    total: usize,
    iter: I,
    depth: usize,
}

impl<'r, I: Iterator<Item = &'r dyn PartialReflect>> From<ReflectedSeq<'_, '_, I>> for Value {
    fn from(input: ReflectedSeq<'_, '_, I>) -> Self {
        let limit = input.state.redaction.max_collection_items;
        let mut values = Vec::with_capacity(input.total.min(limit));
        for element in input.iter.take(limit) {
            values.push(Value::from(ReflectedValue {
                state: input.state,
                value: element,
                depth: input.depth + 1,
            }));
        }
        if input.total > limit {
            values.push(Value::String(format!(
                "… ({} items omitted)",
                input.total - limit
            )));
        }
        Value::Array(values)
    }
}

struct ReflectedMap<'a, 'b> {
    state: &'a mut ReflectState<'b>,
    item: &'a dyn ReflectMap,
    depth: usize,
}

impl From<ReflectedMap<'_, '_>> for Value {
    fn from(input: ReflectedMap<'_, '_>) -> Self {
        let limit = input.state.redaction.max_collection_items;
        let total = input.item.len();
        let mut map = Map::new();
        for (key, entry) in input.item.iter().take(limit) {
            let key_str = match Value::from(ReflectedValue {
                state: input.state,
                value: key,
                depth: input.depth + 1,
            }) {
                Value::String(text) => text,
                other => other.to_string(),
            };
            if bool::from(RedactedField {
                registry: input.state.redaction,
                field_name: &key_str,
            }) {
                input.state.had_redaction = true;
                map.insert(
                    key_str,
                    Value::String(REDACTED_FIELD_PLACEHOLDER.to_string()),
                );
            } else {
                map.insert(
                    key_str,
                    Value::from(ReflectedValue {
                        state: input.state,
                        value: entry,
                        depth: input.depth + 1,
                    }),
                );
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
}

struct ReflectedEnum<'a, 'b> {
    state: &'a mut ReflectState<'b>,
    item: &'a dyn Enum,
    depth: usize,
}

impl From<ReflectedEnum<'_, '_>> for Value {
    fn from(input: ReflectedEnum<'_, '_>) -> Self {
        let variant = input.item.variant_name().to_string();
        match input.item.variant_type() {
            VariantType::Unit => Value::String(variant),
            VariantType::Tuple => {
                let mut fields = Vec::new();
                for index in 0..input.item.field_len() {
                    if let Some(field) = input.item.field_at(index) {
                        fields.push(Value::from(ReflectedValue {
                            state: input.state,
                            value: field,
                            depth: input.depth + 1,
                        }));
                    }
                }
                let payload = if fields.len() == 1 {
                    fields.remove(0)
                } else {
                    Value::Array(fields)
                };
                let mut map = Map::new();
                map.insert(variant, payload);
                Value::Object(map)
            }
            VariantType::Struct => {
                let mut fields = Map::new();
                for index in 0..input.item.field_len() {
                    let name = input
                        .item
                        .name_at(index)
                        .map(str::to_string)
                        .unwrap_or_else(|| index.to_string());
                    if bool::from(RedactedField {
                        registry: input.state.redaction,
                        field_name: &name,
                    }) {
                        input.state.had_redaction = true;
                        fields.insert(name, Value::String(REDACTED_FIELD_PLACEHOLDER.to_string()));
                        continue;
                    }
                    if let Some(field) = input.item.field_at(index) {
                        fields.insert(
                            name,
                            Value::from(ReflectedValue {
                                state: input.state,
                                value: field,
                                depth: input.depth + 1,
                            }),
                        );
                    }
                }
                let mut map = Map::new();
                map.insert(variant, Value::Object(fields));
                Value::Object(map)
            }
        }
    }
}

struct ReflectedOpaque<'a> {
    redaction: &'a RedactionRegistry,
    item: &'a dyn PartialReflect,
}

impl From<ReflectedOpaque<'_>> for Value {
    fn from(input: ReflectedOpaque<'_>) -> Self {
        if let Some(v) = input.item.try_downcast_ref::<bool>() {
            return Value::Bool(*v);
        }
        if let Some(v) = input.item.try_downcast_ref::<String>() {
            return Value::String(String::from(TruncatedText {
                registry: input.redaction,
                value: v,
            }));
        }
        if let Some(v) = input.item.try_downcast_ref::<&str>() {
            return Value::String(String::from(TruncatedText {
                registry: input.redaction,
                value: v,
            }));
        }
        if let Some(v) = input
            .item
            .try_downcast_ref::<std::borrow::Cow<'static, str>>()
        {
            return Value::String(String::from(TruncatedText {
                registry: input.redaction,
                value: v,
            }));
        }
        if let Some(v) = input.item.try_downcast_ref::<i64>() {
            return Value::from(*v);
        }
        if let Some(v) = input.item.try_downcast_ref::<i32>() {
            return Value::from(*v);
        }
        if let Some(v) = input.item.try_downcast_ref::<i16>() {
            return Value::from(*v);
        }
        if let Some(v) = input.item.try_downcast_ref::<i8>() {
            return Value::from(*v);
        }
        if let Some(v) = input.item.try_downcast_ref::<isize>() {
            return Value::from(*v);
        }
        if let Some(v) = input.item.try_downcast_ref::<u64>() {
            return Value::from(*v);
        }
        if let Some(v) = input.item.try_downcast_ref::<u32>() {
            return Value::from(*v);
        }
        if let Some(v) = input.item.try_downcast_ref::<u16>() {
            return Value::from(*v);
        }
        if let Some(v) = input.item.try_downcast_ref::<u8>() {
            return Value::from(*v);
        }
        if let Some(v) = input.item.try_downcast_ref::<usize>() {
            return Value::from(*v);
        }
        if let Some(v) = input.item.try_downcast_ref::<f64>() {
            return serde_json::Number::from_f64(*v)
                .map(Value::Number)
                .unwrap_or_else(|| Value::String(v.to_string()));
        }
        if let Some(v) = input.item.try_downcast_ref::<f32>() {
            return serde_json::Number::from_f64(f64::from(*v))
                .map(Value::Number)
                .unwrap_or_else(|| Value::String(v.to_string()));
        }
        let debug = format!("{:?}", input.item);
        Value::String(String::from(TruncatedText {
            registry: input.redaction,
            value: &debug,
        }))
    }
}
