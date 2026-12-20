use std::collections::BTreeMap;

pub use crate::json_schema_type::JsonSchemaType;
use parse::JsonSchemaParser;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use validate::{JsonSchemaDefinitionCheck, JsonSchemaValueCheck};

mod parse;
mod validate;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct JsonSchema {
    #[serde(
        rename = "type",
        default,
        deserialize_with = "JsonSchema::deserialize_type"
    )]
    schema_type: Option<JsonSchemaType>,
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
    #[serde(default, deserialize_with = "JsonSchema::deserialize_items")]
    items: Option<Box<JsonSchema>>,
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
        self.to_json().serialize(serializer)
    }
}

impl JsonSchema {
    pub fn object() -> Self {
        Self::new(Some(JsonSchemaType::Object))
    }

    pub fn string() -> Self {
        Self::new(Some(JsonSchemaType::String))
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn optional(mut self, name: impl Into<String>, schema: Self) -> Self {
        self.properties.insert(name.into(), schema);
        self
    }

    pub fn required(mut self, name: impl Into<String>, schema: Self) -> Self {
        let name = name.into();
        self.required.push(name.clone());
        self.properties.insert(name, schema);
        self
    }

    pub fn set_property_description(&mut self, name: &str, description: impl Into<String>) {
        if let Some(property) = self.properties.get_mut(name) {
            property.description = Some(description.into());
        }
    }

    pub fn to_json(&self) -> Value {
        JsonSchemaSerializer(self).to_value()
    }

    pub fn validate(&self) -> Result<(), String> {
        JsonSchemaDefinitionCheck { root: self }.check(self, &mut Vec::new(), 0)
    }

    pub fn validate_value(&self, value: &Value) -> Result<(), String> {
        JsonSchemaValueCheck { root: self }.check(self, value, &mut Vec::new(), 0)
    }

    fn deserialize_type<'de, D>(deserializer: D) -> Result<Option<JsonSchemaType>, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        JsonSchemaType::deserialize(deserializer).map(Some)
    }

    fn deserialize_items<'de, D>(deserializer: D) -> Result<Option<Box<Self>>, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        Self::deserialize(deserializer).map(|schema| Some(Box::new(schema)))
    }

    fn new(schema_type: Option<JsonSchemaType>) -> Self {
        Self {
            schema_type,
            description: None,
            required: Vec::new(),
            properties: BTreeMap::new(),
            additional_properties: false,
            definitions: BTreeMap::new(),
            values: Vec::new(),
            min_length: None,
            max_length: None,
            minimum: None,
            maximum: None,
            items: None,
            min_items: None,
            max_items: None,
            one_of: Vec::new(),
            any_of: Vec::new(),
            reference: None,
            constant: None,
        }
    }
}

impl TryFrom<Value> for JsonSchema {
    type Error = String;

    fn try_from(value: Value) -> Result<Self, Self::Error> {
        JsonSchemaParser::parse(value)
    }
}

struct JsonSchemaSerializer<'a>(&'a JsonSchema);

impl JsonSchemaSerializer<'_> {
    fn to_value(&self) -> Value {
        let schema = self.0;
        let mut object = Map::new();
        if let Some(schema_type) = schema.schema_type {
            object.insert(
                "type".to_string(),
                Value::String(schema_type.json_name().to_string()),
            );
        }
        if let Some(description) = &schema.description {
            object.insert(
                "description".to_string(),
                Value::String(description.clone()),
            );
        }
        let has_object_shape = schema.schema_type == Some(JsonSchemaType::Object)
            || !schema.properties.is_empty()
            || !schema.required.is_empty();
        if has_object_shape {
            if !schema.required.is_empty() {
                object.insert("required".to_string(), serde_json::json!(schema.required));
            }
            if schema.schema_type == Some(JsonSchemaType::Object) || !schema.properties.is_empty() {
                let properties = schema
                    .properties
                    .iter()
                    .map(|(name, item)| (name.clone(), item.to_json()))
                    .collect();
                object.insert("properties".to_string(), Value::Object(properties));
            }
            object.insert(
                "additionalProperties".to_string(),
                Value::Bool(schema.additional_properties),
            );
        }
        if !schema.definitions.is_empty() {
            let definitions = schema
                .definitions
                .iter()
                .map(|(name, item)| (name.clone(), item.to_json()))
                .collect();
            object.insert("$defs".to_string(), Value::Object(definitions));
        }
        if !schema.values.is_empty() {
            object.insert("enum".to_string(), serde_json::json!(schema.values));
        }
        if let Some(min_length) = schema.min_length {
            object.insert("minLength".to_string(), Value::from(min_length));
        }
        if let Some(max_length) = schema.max_length {
            object.insert("maxLength".to_string(), Value::from(max_length));
        }
        if let Some(minimum) = schema.minimum {
            object.insert("minimum".to_string(), Value::from(minimum));
        }
        if let Some(maximum) = schema.maximum {
            object.insert("maximum".to_string(), Value::from(maximum));
        }
        if let Some(items) = &schema.items {
            object.insert("items".to_string(), items.to_json());
        }
        if let Some(min_items) = schema.min_items {
            object.insert("minItems".to_string(), Value::from(min_items));
        }
        if let Some(max_items) = schema.max_items {
            object.insert("maxItems".to_string(), Value::from(max_items));
        }
        if !schema.one_of.is_empty() {
            object.insert(
                "oneOf".to_string(),
                Value::Array(schema.one_of.iter().map(JsonSchema::to_json).collect()),
            );
        }
        if !schema.any_of.is_empty() {
            object.insert(
                "anyOf".to_string(),
                Value::Array(schema.any_of.iter().map(JsonSchema::to_json).collect()),
            );
        }
        if let Some(reference) = &schema.reference {
            object.insert("$ref".to_string(), Value::String(reference.clone()));
        }
        if let Some(constant) = &schema.constant {
            object.insert("const".to_string(), Value::String(constant.clone()));
        }
        Value::Object(object)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_object_schema_rejects_unknown_and_invalid_fields() {
        let schema = JsonSchema::object().optional("url", JsonSchema::string());

        assert!(schema.validate_value(&serde_json::json!({})).is_ok());
        assert!(
            schema
                .validate_value(&serde_json::json!({"url": "https://vmux.ai"}))
                .is_ok()
        );
        assert!(
            schema
                .validate_value(&serde_json::json!({"url": 42}))
                .is_err()
        );
        assert!(
            schema
                .validate_value(&serde_json::json!({"other": true}))
                .is_err()
        );
        assert!(schema.validate_value(&Value::Null).is_err());
    }

    #[test]
    fn typed_schema_serializes_as_json_schema() {
        let schema = JsonSchema::object().required("url", JsonSchema::string());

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
        assert!(schema.validate_value(&serde_json::json!("hello")).is_ok());
        let serialized = schema.to_json();
        assert!(serialized.get("anyOf").is_some());
        assert!(serialized.get("oneOf").is_none());

        let typeless = JsonSchema::try_from(serde_json::json!({
            "required": ["name"],
            "properties": { "name": { "type": "string" } }
        }))
        .unwrap();
        let serialized = typeless.to_json();
        assert_eq!(serialized["required"], serde_json::json!(["name"]));
        assert_eq!(
            serialized["properties"]["name"],
            serde_json::json!({ "type": "string" })
        );
        assert_eq!(serialized["additionalProperties"], serde_json::json!(false));
    }
}
