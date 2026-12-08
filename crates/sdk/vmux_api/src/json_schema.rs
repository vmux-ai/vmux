use std::collections::BTreeMap;

pub use crate::json_schema_type::JsonSchemaType;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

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

    pub fn to_json(&self) -> Value {
        let mut object = Map::new();
        if let Some(schema_type) = self.schema_type {
            object.insert(
                "type".to_string(),
                Value::String(schema_type.json_name().to_string()),
            );
        }
        if let Some(description) = &self.description {
            object.insert(
                "description".to_string(),
                Value::String(description.clone()),
            );
        }
        if self.schema_type == Some(JsonSchemaType::Object) {
            if !self.required.is_empty() {
                object.insert("required".to_string(), serde_json::json!(self.required));
            }
            let properties = self
                .properties
                .iter()
                .map(|(name, schema)| (name.clone(), schema.to_json()))
                .collect();
            object.insert("properties".to_string(), Value::Object(properties));
            object.insert(
                "additionalProperties".to_string(),
                Value::Bool(self.additional_properties),
            );
        }
        if !self.definitions.is_empty() {
            let definitions = self
                .definitions
                .iter()
                .map(|(name, schema)| (name.clone(), schema.to_json()))
                .collect();
            object.insert("$defs".to_string(), Value::Object(definitions));
        }
        if !self.values.is_empty() {
            object.insert("enum".to_string(), serde_json::json!(self.values));
        }
        if let Some(min_length) = self.min_length {
            object.insert("minLength".to_string(), Value::from(min_length));
        }
        if let Some(max_length) = self.max_length {
            object.insert("maxLength".to_string(), Value::from(max_length));
        }
        if let Some(minimum) = self.minimum {
            object.insert("minimum".to_string(), Value::from(minimum));
        }
        if let Some(maximum) = self.maximum {
            object.insert("maximum".to_string(), Value::from(maximum));
        }
        if let Some(items) = &self.items {
            object.insert("items".to_string(), items.to_json());
        }
        if let Some(min_items) = self.min_items {
            object.insert("minItems".to_string(), Value::from(min_items));
        }
        if let Some(max_items) = self.max_items {
            object.insert("maxItems".to_string(), Value::from(max_items));
        }
        if !self.one_of.is_empty() {
            object.insert(
                "oneOf".to_string(),
                Value::Array(self.one_of.iter().map(Self::to_json).collect()),
            );
        }
        if let Some(reference) = &self.reference {
            object.insert("$ref".to_string(), Value::String(reference.clone()));
        }
        if let Some(constant) = &self.constant {
            object.insert("const".to_string(), Value::String(constant.clone()));
        }
        Value::Object(object)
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
            reference: None,
            constant: None,
        }
    }
}

const MAX_SCHEMA_DEPTH: usize = 64;

struct JsonSchemaDefinitionCheck<'a> {
    root: &'a JsonSchema,
}

impl<'a> JsonSchemaDefinitionCheck<'a> {
    fn check(
        &self,
        schema: &'a JsonSchema,
        active_refs: &mut Vec<&'a str>,
        depth: usize,
    ) -> Result<(), String> {
        if depth > MAX_SCHEMA_DEPTH {
            return Err("input schema exceeds maximum nesting depth".to_string());
        }
        if schema.schema_type == Some(JsonSchemaType::Array) && schema.items.is_none() {
            return Err("array input schema must define items".to_string());
        }
        if schema.schema_type.is_none()
            && schema.one_of.is_empty()
            && schema.reference.is_none()
            && schema.constant.is_none()
            && schema.description.is_none()
        {
            return Err("input schema must define a type or schema keyword".to_string());
        }
        self.check_ref_chain(schema, active_refs, depth)?;
        for property in schema.properties.values() {
            self.check(property, &mut Vec::new(), depth + 1)?;
        }
        if std::ptr::eq(schema, self.root) {
            for (name, definition) in &schema.definitions {
                let mut refs = vec![name.as_str()];
                self.check(definition, &mut refs, depth + 1)?;
            }
        }
        if let Some(items) = &schema.items {
            self.check(items, &mut Vec::new(), depth + 1)?;
        }
        for branch in &schema.one_of {
            self.check(branch, active_refs, depth + 1)?;
        }
        Ok(())
    }

    fn check_ref_chain(
        &self,
        schema: &'a JsonSchema,
        active_refs: &mut Vec<&'a str>,
        depth: usize,
    ) -> Result<(), String> {
        if depth > MAX_SCHEMA_DEPTH {
            return Err("input schema exceeds maximum nesting depth".to_string());
        }
        let Some(reference) = schema.reference.as_deref() else {
            return Ok(());
        };
        let name = reference
            .strip_prefix("#/$defs/")
            .ok_or_else(|| format!("unsupported input schema reference: {reference}"))?;
        if active_refs.contains(&name) {
            return Err(format!("cyclic input schema reference: {reference}"));
        }
        let target = self
            .root
            .definitions
            .get(name)
            .ok_or_else(|| format!("unknown input schema reference: {reference}"))?;
        active_refs.push(name);
        let mut result = self.check_ref_chain(target, active_refs, depth + 1);
        if result.is_ok() {
            for branch in &target.one_of {
                result = self.check_ref_chain(branch, active_refs, depth + 1);
                if result.is_err() {
                    break;
                }
            }
        }
        active_refs.pop();
        result
    }
}

struct JsonSchemaValueCheck<'a> {
    root: &'a JsonSchema,
}

impl<'a> JsonSchemaValueCheck<'a> {
    fn check(
        &self,
        schema: &'a JsonSchema,
        value: &Value,
        active_refs: &mut Vec<&'a str>,
        depth: usize,
    ) -> Result<(), String> {
        if depth > MAX_SCHEMA_DEPTH {
            return Err("input exceeds maximum validation depth".to_string());
        }
        if let Some(reference) = schema.reference.as_deref() {
            let name = reference
                .strip_prefix("#/$defs/")
                .ok_or_else(|| format!("unsupported input schema reference: {reference}"))?;
            if active_refs.contains(&name) {
                return Err(format!("cyclic input schema reference: {reference}"));
            }
            let target = self
                .root
                .definitions
                .get(name)
                .ok_or_else(|| format!("unknown input schema reference: {reference}"))?;
            active_refs.push(name);
            let result = self.check(target, value, active_refs, depth + 1);
            active_refs.pop();
            result?;
        }
        JsonSchemaScalarCheck(schema).validate(value)?;
        if let Some(values) = value.as_array() {
            JsonSchemaContainerCheck { root: self.root }.validate_array(schema, values, depth)?;
        }
        if let Some(object) = value.as_object() {
            JsonSchemaContainerCheck { root: self.root }.validate_object(schema, object, depth)?;
        }
        if !schema.one_of.is_empty() {
            let mut matches = 0usize;
            for branch in &schema.one_of {
                if self.check(branch, value, active_refs, depth + 1).is_ok() {
                    matches += 1;
                }
            }
            if matches != 1 {
                return Err("must match exactly one input shape".to_string());
            }
        }
        Ok(())
    }
}

struct JsonSchemaContainerCheck<'a> {
    root: &'a JsonSchema,
}

impl<'a> JsonSchemaContainerCheck<'a> {
    fn validate_array(
        &self,
        schema: &'a JsonSchema,
        values: &[Value],
        depth: usize,
    ) -> Result<(), String> {
        if let Some(minimum) = schema.min_items
            && values.len() < minimum as usize
        {
            return Err(format!("must contain at least {minimum} items"));
        }
        if let Some(maximum) = schema.max_items
            && values.len() > maximum as usize
        {
            return Err(format!("must contain at most {maximum} items"));
        }
        if let Some(items) = &schema.items {
            let checker = JsonSchemaValueCheck { root: self.root };
            for (index, value) in values.iter().enumerate() {
                checker
                    .check(items, value, &mut Vec::new(), depth + 1)
                    .map_err(|error| format!("item {index}: {error}"))?;
            }
        }
        Ok(())
    }

    fn validate_object(
        &self,
        schema: &'a JsonSchema,
        object: &Map<String, Value>,
        depth: usize,
    ) -> Result<(), String> {
        for required in &schema.required {
            if !object.contains_key(required) {
                return Err(format!("{required} is required"));
            }
        }
        if !schema.additional_properties {
            for name in object.keys() {
                if !schema.properties.contains_key(name) {
                    return Err(format!("unknown argument {name}"));
                }
            }
        }
        let checker = JsonSchemaValueCheck { root: self.root };
        for (name, property) in &schema.properties {
            if let Some(value) = object.get(name) {
                checker
                    .check(property, value, &mut Vec::new(), depth + 1)
                    .map_err(|error| format!("{name}: {error}"))?;
            }
        }
        Ok(())
    }
}

struct JsonSchemaScalarCheck<'a>(&'a JsonSchema);

impl JsonSchemaScalarCheck<'_> {
    fn validate(&self, value: &Value) -> Result<(), String> {
        let schema = self.0;
        if let Some(schema_type) = schema.schema_type
            && !schema_type.accepts(value)
        {
            return Err(format!("expected {}", schema_type.json_name()));
        }
        if let Some(constant) = &schema.constant
            && value.as_str() != Some(constant)
        {
            return Err(format!("expected {constant}"));
        }
        if !schema.values.is_empty()
            && !value
                .as_str()
                .is_some_and(|value| schema.values.iter().any(|allowed| allowed == value))
        {
            return Err(format!("expected one of {}", schema.values.join(", ")));
        }
        if let Some(value) = value.as_str() {
            let length = value.chars().count() as u64;
            if let Some(minimum) = schema.min_length
                && length < minimum
            {
                return Err(format!("must contain at least {minimum} characters"));
            }
            if let Some(maximum) = schema.max_length
                && length > maximum
            {
                return Err(format!("must contain at most {maximum} characters"));
            }
        }
        if let Some(number) = value.as_i64() {
            if let Some(minimum) = schema.minimum
                && number < minimum
            {
                return Err(format!("must be at least {minimum}"));
            }
            if let Some(maximum) = schema.maximum
                && number > maximum
            {
                return Err(format!("must be at most {maximum}"));
            }
        } else if value.as_u64().is_some() {
            if let Some(maximum) = schema.maximum {
                return Err(format!("must be at most {maximum}"));
            }
        } else if let Some(number) = value.as_f64() {
            if !number.is_finite() {
                return Err("must be a finite number".to_string());
            }
            if let Some(minimum) = schema.minimum
                && number < minimum as f64
            {
                return Err(format!("must be at least {minimum}"));
            }
            if let Some(maximum) = schema.maximum
                && number > maximum as f64
            {
                return Err(format!("must be at most {maximum}"));
            }
        }
        Ok(())
    }
}

impl TryFrom<Value> for JsonSchema {
    type Error = String;

    fn try_from(value: Value) -> Result<Self, Self::Error> {
        JsonSchemaParser::parse(value)
    }
}

struct JsonSchemaParser {
    fields: Map<String, Value>,
}

impl JsonSchemaParser {
    fn parse(value: Value) -> Result<JsonSchema, String> {
        let Value::Object(fields) = value else {
            return Err("input schema must be an object".to_string());
        };
        Self { fields }.finish()
    }

    fn finish(mut self) -> Result<JsonSchema, String> {
        let schema_type = self.schema_type()?;
        let mut schema = JsonSchema::new(schema_type);
        schema.description = self.string("description")?;
        schema.required = self.strings("required")?;
        schema.properties = self.schemas("properties")?;
        schema.additional_properties = self.boolean("additionalProperties")?.unwrap_or_default();
        schema.definitions = self.schemas("$defs")?;
        schema.values = self.strings("enum")?;
        schema.min_length = self.unsigned_integer("minLength")?;
        schema.max_length = self.unsigned_integer("maxLength")?;
        schema.minimum = self.integer("minimum")?;
        schema.maximum = self.integer("maximum")?;
        schema.items = self.schema("items")?.map(Box::new);
        schema.min_items = self.unsigned_integer("minItems")?;
        schema.max_items = self.unsigned_integer("maxItems")?;
        schema.one_of = self.alternatives()?;
        schema.reference = self.string("$ref")?;
        schema.constant = self.string("const")?;
        if let Some(name) = self.fields.keys().next() {
            return Err(format!("unsupported input schema keyword: {name}"));
        }
        schema.validate()?;
        Ok(schema)
    }

    fn schema_type(&mut self) -> Result<Option<JsonSchemaType>, String> {
        let Some(value) = self.fields.remove("type") else {
            return Ok(None);
        };
        let Some(value) = value.as_str() else {
            return Err("input schema type must be a string".to_string());
        };
        let schema_type = match value {
            "object" => JsonSchemaType::Object,
            "string" => JsonSchemaType::String,
            "integer" => JsonSchemaType::Integer,
            "number" => JsonSchemaType::Number,
            "boolean" => JsonSchemaType::Boolean,
            "array" => JsonSchemaType::Array,
            _ => return Err(format!("unsupported input schema type: {value}")),
        };
        Ok(Some(schema_type))
    }

    fn string(&mut self, name: &str) -> Result<Option<String>, String> {
        let Some(value) = self.fields.remove(name) else {
            return Ok(None);
        };
        let Some(value) = value.as_str() else {
            return Err(format!(
                "input schema {} must be a string",
                Self::label(name)
            ));
        };
        Ok(Some(value.to_string()))
    }

    fn boolean(&mut self, name: &str) -> Result<Option<bool>, String> {
        let Some(value) = self.fields.remove(name) else {
            return Ok(None);
        };
        let Some(value) = value.as_bool() else {
            return Err(format!("input schema {name} must be a boolean"));
        };
        Ok(Some(value))
    }

    fn strings(&mut self, name: &str) -> Result<Vec<String>, String> {
        let Some(value) = self.fields.remove(name) else {
            return Ok(Vec::new());
        };
        let Value::Array(values) = value else {
            return Err("input schema value must be an array".to_string());
        };
        let mut strings = Vec::with_capacity(values.len());
        for value in values {
            let Value::String(value) = value else {
                return Err("input schema array values must be strings".to_string());
            };
            strings.push(value);
        }
        Ok(strings)
    }

    fn schemas(&mut self, name: &str) -> Result<BTreeMap<String, JsonSchema>, String> {
        let Some(value) = self.fields.remove(name) else {
            return Ok(BTreeMap::new());
        };
        let Value::Object(values) = value else {
            return Err("input schema properties must be an object".to_string());
        };
        let mut schemas = BTreeMap::new();
        for (name, value) in values {
            schemas.insert(name, JsonSchema::try_from(value)?);
        }
        Ok(schemas)
    }

    fn schema(&mut self, name: &str) -> Result<Option<JsonSchema>, String> {
        let Some(value) = self.fields.remove(name) else {
            return Ok(None);
        };
        Ok(Some(JsonSchema::try_from(value)?))
    }

    fn alternatives(&mut self) -> Result<Vec<JsonSchema>, String> {
        let value = match self.fields.remove("oneOf") {
            Some(value) => Some(value),
            None => self.fields.remove("anyOf"),
        };
        let Some(value) = value else {
            return Ok(Vec::new());
        };
        let Value::Array(values) = value else {
            return Err("input schema oneOf must be an array".to_string());
        };
        let mut schemas = Vec::with_capacity(values.len());
        for value in values {
            schemas.push(JsonSchema::try_from(value)?);
        }
        Ok(schemas)
    }

    fn unsigned_integer(&mut self, name: &str) -> Result<Option<u64>, String> {
        let Some(value) = self.fields.remove(name) else {
            return Ok(None);
        };
        let Some(value) = value.as_u64() else {
            return Err(format!("input schema {name} must be an unsigned integer"));
        };
        Ok(Some(value))
    }

    fn integer(&mut self, name: &str) -> Result<Option<i64>, String> {
        let Some(value) = self.fields.remove(name) else {
            return Ok(None);
        };
        let Some(value) = value.as_i64() else {
            return Err(format!("input schema {name} must be an integer"));
        };
        Ok(Some(value))
    }

    fn label(name: &str) -> &str {
        match name {
            "$ref" => "reference",
            name => name,
        }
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
}
