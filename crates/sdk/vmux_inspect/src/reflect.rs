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

use crate::redaction::{RedactionPolicy, RedactionRegistry};

pub(crate) struct ReflectEncoder<'a> {
    redaction: &'a RedactionRegistry,
    had_redaction: bool,
}

impl<'a> ReflectEncoder<'a> {
    pub(crate) fn new(redaction: &'a RedactionRegistry) -> Self {
        Self {
            redaction,
            had_redaction: false,
        }
    }

    pub(crate) fn encode_json(mut self, value: &dyn PartialReflect) -> (String, bool) {
        let json = self.encode(value, 0);
        let text = serde_json::to_string_pretty(&json).unwrap_or_else(|_| "null".to_string());
        (text, self.had_redaction)
    }

    fn encode(&mut self, value: &dyn PartialReflect, depth: usize) -> Value {
        let type_path = value.reflect_type_path();
        let type_id = value.get_represented_type_info().map(|info| info.type_id());
        if RedactionPolicy(self.redaction).is_type_redacted(type_id, type_path) {
            self.had_redaction = true;
            return Value::String(RedactionPolicy::redacted_type_placeholder(type_path));
        }
        if depth >= RedactionPolicy(self.redaction).max_depth() {
            return Value::String(format!("<depth limit: {type_path}>"));
        }
        if let Some(name) = value.try_downcast_ref::<bevy_ecs::name::Name>() {
            return Value::String(RedactionPolicy(self.redaction).truncate_string(name.as_str()));
        }
        match value.reflect_ref() {
            ReflectRef::Struct(item) => self.encode_struct(item, depth),
            ReflectRef::TupleStruct(item) => self.encode_tuple_struct(item, depth),
            ReflectRef::Tuple(item) => self.encode_tuple(item, depth),
            ReflectRef::List(item) => CollectionEncoder(self).encode_list(item, depth),
            ReflectRef::Array(item) => CollectionEncoder(self).encode_array(item, depth),
            ReflectRef::Map(item) => CollectionEncoder(self).encode_map(item, depth),
            ReflectRef::Set(item) => CollectionEncoder(self).encode_set(item, depth),
            ReflectRef::Enum(item) => EnumEncoder(self).encode(item, depth),
            ReflectRef::Opaque(item) => OpaqueEncoder(self.redaction).encode(item),
            #[allow(unreachable_patterns)]
            _ => Value::String(format!("<{type_path}>")),
        }
    }

    fn encode_struct(&mut self, item: &dyn Struct, depth: usize) -> Value {
        let mut map = Map::new();
        for index in 0..item.field_len() {
            let name = item
                .name_at(index)
                .map(str::to_string)
                .unwrap_or_else(|| index.to_string());
            if RedactionPolicy(self.redaction).is_field_redacted(&name) {
                self.had_redaction = true;
                map.insert(
                    name,
                    Value::String(RedactionPolicy::redacted_field_placeholder()),
                );
                continue;
            }
            if let Some(field) = item.field_at(index) {
                map.insert(name, self.encode(field, depth + 1));
            }
        }
        Value::Object(map)
    }

    fn encode_tuple_struct(&mut self, item: &dyn TupleStruct, depth: usize) -> Value {
        if item.field_len() == 1
            && let Some(inner) = item.field(0)
        {
            return self.encode(inner, depth + 1);
        }
        let mut values = Vec::new();
        for index in 0..item.field_len() {
            if let Some(field) = item.field(index) {
                values.push(self.encode(field, depth + 1));
            }
        }
        Value::Array(values)
    }

    fn encode_tuple(&mut self, item: &dyn Tuple, depth: usize) -> Value {
        let mut values = Vec::new();
        for index in 0..item.field_len() {
            if let Some(field) = item.field(index) {
                values.push(self.encode(field, depth + 1));
            }
        }
        Value::Array(values)
    }
}

struct CollectionEncoder<'a, 'b>(&'a mut ReflectEncoder<'b>);

impl CollectionEncoder<'_, '_> {
    fn encode_list(&mut self, item: &dyn List, depth: usize) -> Value {
        self.encode_seq(item.len(), item.iter(), depth)
    }

    fn encode_array(&mut self, item: &dyn Array, depth: usize) -> Value {
        self.encode_seq(item.len(), item.iter(), depth)
    }

    fn encode_set(&mut self, item: &dyn Set, depth: usize) -> Value {
        self.encode_seq(item.len(), item.iter(), depth)
    }

    fn encode_seq<'r>(
        &mut self,
        total: usize,
        iter: impl Iterator<Item = &'r dyn PartialReflect>,
        depth: usize,
    ) -> Value {
        let limit = RedactionPolicy(self.0.redaction).max_collection_items();
        let mut values = Vec::with_capacity(total.min(limit));
        for element in iter.take(limit) {
            values.push(self.0.encode(element, depth + 1));
        }
        if total > limit {
            values.push(Value::String(format!(
                "… ({} items omitted)",
                total - limit
            )));
        }
        Value::Array(values)
    }

    fn encode_map(&mut self, item: &dyn ReflectMap, depth: usize) -> Value {
        let limit = RedactionPolicy(self.0.redaction).max_collection_items();
        let total = item.len();
        let mut map = Map::new();
        for (key, entry) in item.iter().take(limit) {
            let key_str = match self.0.encode(key, depth + 1) {
                Value::String(text) => text,
                other => other.to_string(),
            };
            if RedactionPolicy(self.0.redaction).is_field_redacted(&key_str) {
                self.0.had_redaction = true;
                map.insert(
                    key_str,
                    Value::String(RedactionPolicy::redacted_field_placeholder()),
                );
            } else {
                map.insert(key_str, self.0.encode(entry, depth + 1));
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

struct EnumEncoder<'a, 'b>(&'a mut ReflectEncoder<'b>);

impl EnumEncoder<'_, '_> {
    fn encode(&mut self, item: &dyn Enum, depth: usize) -> Value {
        let variant = item.variant_name().to_string();
        match item.variant_type() {
            VariantType::Unit => Value::String(variant),
            VariantType::Tuple => {
                let mut fields = Vec::new();
                for index in 0..item.field_len() {
                    if let Some(field) = item.field_at(index) {
                        fields.push(self.0.encode(field, depth + 1));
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
                for index in 0..item.field_len() {
                    let name = item
                        .name_at(index)
                        .map(str::to_string)
                        .unwrap_or_else(|| index.to_string());
                    if RedactionPolicy(self.0.redaction).is_field_redacted(&name) {
                        self.0.had_redaction = true;
                        fields.insert(
                            name,
                            Value::String(RedactionPolicy::redacted_field_placeholder()),
                        );
                        continue;
                    }
                    if let Some(field) = item.field_at(index) {
                        fields.insert(name, self.0.encode(field, depth + 1));
                    }
                }
                let mut map = Map::new();
                map.insert(variant, Value::Object(fields));
                Value::Object(map)
            }
        }
    }
}

struct OpaqueEncoder<'a>(&'a RedactionRegistry);

impl OpaqueEncoder<'_> {
    fn encode(&self, item: &dyn PartialReflect) -> Value {
        if let Some(v) = item.try_downcast_ref::<bool>() {
            return Value::Bool(*v);
        }
        if let Some(v) = item.try_downcast_ref::<String>() {
            return Value::String(RedactionPolicy(self.0).truncate_string(v));
        }
        if let Some(v) = item.try_downcast_ref::<&str>() {
            return Value::String(RedactionPolicy(self.0).truncate_string(v));
        }
        if let Some(v) = item.try_downcast_ref::<std::borrow::Cow<'static, str>>() {
            return Value::String(RedactionPolicy(self.0).truncate_string(v));
        }
        if let Some(v) = item.try_downcast_ref::<i64>() {
            return Value::from(*v);
        }
        if let Some(v) = item.try_downcast_ref::<i32>() {
            return Value::from(*v);
        }
        if let Some(v) = item.try_downcast_ref::<i16>() {
            return Value::from(*v);
        }
        if let Some(v) = item.try_downcast_ref::<i8>() {
            return Value::from(*v);
        }
        if let Some(v) = item.try_downcast_ref::<isize>() {
            return Value::from(*v);
        }
        if let Some(v) = item.try_downcast_ref::<u64>() {
            return Value::from(*v);
        }
        if let Some(v) = item.try_downcast_ref::<u32>() {
            return Value::from(*v);
        }
        if let Some(v) = item.try_downcast_ref::<u16>() {
            return Value::from(*v);
        }
        if let Some(v) = item.try_downcast_ref::<u8>() {
            return Value::from(*v);
        }
        if let Some(v) = item.try_downcast_ref::<usize>() {
            return Value::from(*v);
        }
        if let Some(v) = item.try_downcast_ref::<f64>() {
            return serde_json::Number::from_f64(*v)
                .map(Value::Number)
                .unwrap_or_else(|| Value::String(v.to_string()));
        }
        if let Some(v) = item.try_downcast_ref::<f32>() {
            return serde_json::Number::from_f64(f64::from(*v))
                .map(Value::Number)
                .unwrap_or_else(|| Value::String(v.to_string()));
        }
        let debug = format!("{item:?}");
        Value::String(RedactionPolicy(self.0).truncate_string(&debug))
    }
}
