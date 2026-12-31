use std::collections::BTreeMap;

pub use crate::json_schema_type::JsonSchemaType;
pub use error::JsonSchemaError;
use parse::UnvalidatedJsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use validate::{DefinitionValidation, ValueValidation};

mod error;
mod parse;
mod validate;

#[derive(Clone, Debug, Eq, PartialEq)]
struct Present<T>(Option<T>);

impl<T> Default for Present<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Present<T> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        T::deserialize(deserializer).map(|value| Self(Some(value)))
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct JsonSchema {
    #[serde(rename = "type", default)]
    schema_type: Present<JsonSchemaType>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    required: Vec<String>,
    #[serde(default)]
    properties: BTreeMap<String, JsonSchema>,
    #[serde(default)]
    additional_properties: bool,
    #[serde(default)]
    definitions: BTreeMap<String, JsonSchema>,
    #[serde(default)]
    values: Vec<String>,
    #[serde(default)]
    min_length: Option<u64>,
    #[serde(default)]
    max_length: Option<u64>,
    #[serde(default)]
    minimum: Option<i64>,
    #[serde(default)]
    maximum: Option<i64>,
    #[serde(default)]
    items: Present<Box<JsonSchema>>,
    #[serde(default)]
    min_items: Option<u64>,
    #[serde(default)]
    max_items: Option<u64>,
    #[serde(default)]
    one_of: Vec<JsonSchema>,
    #[serde(default)]
    any_of: Vec<JsonSchema>,
    #[serde(default)]
    reference: Option<String>,
    #[serde(default)]
    constant: Option<String>,
}

impl Serialize for JsonSchema {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        Value::from(self).serialize(serializer)
    }
}

impl From<JsonSchemaType> for JsonSchema {
    fn from(schema_type: JsonSchemaType) -> Self {
        Self {
            schema_type: Present(Some(schema_type)),
            ..Self::default()
        }
    }
}

impl From<(JsonSchema, &str, String)> for JsonSchema {
    fn from((mut schema, name, description): (JsonSchema, &str, String)) -> Self {
        if let Some(property) = schema.properties.get_mut(name) {
            property.description = Some(description);
        }
        schema
    }
}

#[derive(Clone, Copy, Debug)]
pub struct JsonSchemaValueCheck<'a>(pub &'a JsonSchema, pub &'a Value);

impl TryFrom<JsonSchemaValueCheck<'_>> for () {
    type Error = JsonSchemaError;

    fn try_from(input: JsonSchemaValueCheck<'_>) -> Result<Self, Self::Error> {
        let JsonSchemaValueCheck(schema, value) = input;
        Self::try_from(ValueValidation {
            root: schema,
            schema,
            value,
            active_refs: &mut Vec::new(),
            depth: 0,
        })
    }
}

impl TryFrom<&JsonSchema> for () {
    type Error = JsonSchemaError;

    fn try_from(schema: &JsonSchema) -> Result<Self, Self::Error> {
        Self::try_from(DefinitionValidation {
            root: schema,
            schema,
            active_refs: &mut Vec::new(),
            depth: 0,
        })
    }
}

impl TryFrom<Value> for JsonSchema {
    type Error = JsonSchemaError;

    fn try_from(value: Value) -> Result<Self, Self::Error> {
        let schema = UnvalidatedJsonSchema::try_from(value)?.0;
        <()>::try_from(&schema)?;
        Ok(schema)
    }
}

impl From<&JsonSchema> for Value {
    fn from(schema: &JsonSchema) -> Self {
        let mut object = Map::new();
        if let Some(schema_type) = schema.schema_type.0 {
            object.insert(
                "type".to_string(),
                Self::String(<&'static str>::from(schema_type).to_string()),
            );
        }
        if let Some(description) = &schema.description {
            object.insert("description".to_string(), Self::String(description.clone()));
        }
        let has_object_shape = schema.schema_type.0 == Some(JsonSchemaType::Object)
            || !schema.properties.is_empty()
            || !schema.required.is_empty();
        if has_object_shape {
            if !schema.required.is_empty() {
                object.insert("required".to_string(), serde_json::json!(schema.required));
            }
            if schema.schema_type.0 == Some(JsonSchemaType::Object) || !schema.properties.is_empty()
            {
                let properties = schema
                    .properties
                    .iter()
                    .map(|(name, item)| (name.clone(), Self::from(item)))
                    .collect();
                object.insert("properties".to_string(), Self::Object(properties));
            }
            object.insert(
                "additionalProperties".to_string(),
                Self::Bool(schema.additional_properties),
            );
        }
        if !schema.definitions.is_empty() {
            let definitions = schema
                .definitions
                .iter()
                .map(|(name, item)| (name.clone(), Self::from(item)))
                .collect();
            object.insert("$defs".to_string(), Self::Object(definitions));
        }
        if !schema.values.is_empty() {
            object.insert("enum".to_string(), serde_json::json!(schema.values));
        }
        if let Some(min_length) = schema.min_length {
            object.insert("minLength".to_string(), Self::from(min_length));
        }
        if let Some(max_length) = schema.max_length {
            object.insert("maxLength".to_string(), Self::from(max_length));
        }
        if let Some(minimum) = schema.minimum {
            object.insert("minimum".to_string(), Self::from(minimum));
        }
        if let Some(maximum) = schema.maximum {
            object.insert("maximum".to_string(), Self::from(maximum));
        }
        if let Some(items) = &schema.items.0 {
            object.insert("items".to_string(), Self::from(items.as_ref()));
        }
        if let Some(min_items) = schema.min_items {
            object.insert("minItems".to_string(), Self::from(min_items));
        }
        if let Some(max_items) = schema.max_items {
            object.insert("maxItems".to_string(), Self::from(max_items));
        }
        if !schema.one_of.is_empty() {
            object.insert(
                "oneOf".to_string(),
                Self::Array(schema.one_of.iter().map(Self::from).collect()),
            );
        }
        if !schema.any_of.is_empty() {
            object.insert(
                "anyOf".to_string(),
                Self::Array(schema.any_of.iter().map(Self::from).collect()),
            );
        }
        if let Some(reference) = &schema.reference {
            object.insert("$ref".to_string(), Self::String(reference.clone()));
        }
        if let Some(constant) = &schema.constant {
            object.insert("const".to_string(), Self::String(constant.clone()));
        }
        Self::Object(object)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_object_schema_rejects_unknown_and_invalid_fields() {
        let schema = JsonSchema::try_from(serde_json::json!({
            "type": "object",
            "properties": { "url": { "type": "string" } }
        }))
        .unwrap();

        assert!(<()>::try_from(JsonSchemaValueCheck(&schema, &serde_json::json!({}))).is_ok());
        assert!(
            <()>::try_from(JsonSchemaValueCheck(
                &schema,
                &serde_json::json!({"url": "https://vmux.ai"}),
            ))
            .is_ok()
        );
        assert!(
            <()>::try_from(JsonSchemaValueCheck(
                &schema,
                &serde_json::json!({"url": 42})
            ))
            .is_err()
        );
        assert!(
            <()>::try_from(JsonSchemaValueCheck(
                &schema,
                &serde_json::json!({"other": true}),
            ))
            .is_err()
        );
        assert!(<()>::try_from(JsonSchemaValueCheck(&schema, &Value::Null)).is_err());
    }

    #[test]
    fn typed_schema_serializes_as_json_schema() {
        let schema = JsonSchema::try_from(serde_json::json!({
            "type": "object",
            "required": ["url"],
            "properties": { "url": { "type": "string" } }
        }))
        .unwrap();

        assert_eq!(
            serde_json::to_value(schema).unwrap(),
            serde_json::json!({
                "type": "object",
                "required": ["url"],
                "properties": {"url": {"type": "string"}},
                "additionalProperties": false,
            })
        );
    }

    #[test]
    fn any_of_allows_multiple_matching_branches_and_preserves_typeless_object_keywords() {
        let schema = JsonSchema::try_from(serde_json::json!({
            "anyOf": [
                { "type": "string", "minLength": 1 },
                { "type": "string", "maxLength": 10 }
            ]
        }))
        .unwrap();
        assert!(<()>::try_from(JsonSchemaValueCheck(&schema, &serde_json::json!("hello"))).is_ok());
        let serialized = Value::from(&schema);
        assert!(serialized.get("anyOf").is_some());
        assert!(serialized.get("oneOf").is_none());

        let typeless = JsonSchema::try_from(serde_json::json!({
            "required": ["name"],
            "properties": { "name": { "type": "string" } }
        }))
        .unwrap();
        let serialized = Value::from(&typeless);
        assert_eq!(serialized["required"], serde_json::json!(["name"]));
        assert_eq!(
            serialized["properties"]["name"],
            serde_json::json!({ "type": "string" })
        );
        assert_eq!(serialized["additionalProperties"], serde_json::json!(false));
    }

    #[test]
    fn serde_deserialization_accepts_present_fields_and_rejects_null_type_or_items() {
        let parsed: JsonSchema = serde_json::from_value(serde_json::json!({
            "type": "Array",
            "items": { "type": "String" }
        }))
        .unwrap();
        assert_eq!(parsed.schema_type.0, Some(JsonSchemaType::Array));
        assert_eq!(
            parsed.items.0.as_deref().and_then(|s| s.schema_type.0),
            Some(JsonSchemaType::String)
        );
        assert!(serde_json::from_value::<JsonSchema>(serde_json::json!({ "type": null })).is_err());
        assert!(
            serde_json::from_value::<JsonSchema>(serde_json::json!({ "items": null })).is_err()
        );
    }
}
