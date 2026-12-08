use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::{JsonSchema, JsonSchemaType};

pub(super) struct JsonSchemaParser {
    fields: Map<String, Value>,
}

impl JsonSchemaParser {
    pub(super) fn parse(value: Value) -> Result<JsonSchema, String> {
        let schema = Self::parse_unvalidated(value)?;
        schema.validate()?;
        Ok(schema)
    }

    fn parse_unvalidated(value: Value) -> Result<JsonSchema, String> {
        let Value::Object(fields) = value else {
            return Err("input schema must be an object".to_string());
        };
        Self { fields }.finish()
    }

    fn finish(mut self) -> Result<JsonSchema, String> {
        let schema_type = JsonSchemaScalarReader(&mut self.fields).schema_type()?;
        let mut schema = JsonSchema::new(schema_type);
        schema.description = JsonSchemaScalarReader(&mut self.fields).string("description")?;
        schema.required = JsonSchemaNestedReader(&mut self.fields).strings("required")?;
        schema.properties = JsonSchemaNestedReader(&mut self.fields).schemas("properties")?;
        schema.additional_properties = JsonSchemaScalarReader(&mut self.fields)
            .boolean("additionalProperties")?
            .unwrap_or_default();
        schema.definitions = JsonSchemaNestedReader(&mut self.fields).schemas("$defs")?;
        schema.values = JsonSchemaNestedReader(&mut self.fields).strings("enum")?;
        schema.min_length =
            JsonSchemaScalarReader(&mut self.fields).unsigned_integer("minLength")?;
        schema.max_length =
            JsonSchemaScalarReader(&mut self.fields).unsigned_integer("maxLength")?;
        schema.minimum = JsonSchemaScalarReader(&mut self.fields).integer("minimum")?;
        schema.maximum = JsonSchemaScalarReader(&mut self.fields).integer("maximum")?;
        schema.items = JsonSchemaNestedReader(&mut self.fields)
            .schema("items")?
            .map(Box::new);
        schema.min_items = JsonSchemaScalarReader(&mut self.fields).unsigned_integer("minItems")?;
        schema.max_items = JsonSchemaScalarReader(&mut self.fields).unsigned_integer("maxItems")?;
        schema.one_of = JsonSchemaNestedReader(&mut self.fields).alternatives()?;
        schema.reference = JsonSchemaScalarReader(&mut self.fields).string("$ref")?;
        schema.constant = JsonSchemaScalarReader(&mut self.fields).string("const")?;
        if let Some(name) = self.fields.keys().next() {
            return Err(format!("unsupported input schema keyword: {name}"));
        }
        Ok(schema)
    }
}

struct JsonSchemaScalarReader<'a>(&'a mut Map<String, Value>);

impl JsonSchemaScalarReader<'_> {
    fn schema_type(&mut self) -> Result<Option<JsonSchemaType>, String> {
        let Some(value) = self.0.remove("type") else {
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
        let Some(value) = self.0.remove(name) else {
            return Ok(None);
        };
        let Some(value) = value.as_str() else {
            let label = if name == "$ref" { "reference" } else { name };
            return Err(format!("input schema {label} must be a string"));
        };
        Ok(Some(value.to_string()))
    }

    fn boolean(&mut self, name: &str) -> Result<Option<bool>, String> {
        let Some(value) = self.0.remove(name) else {
            return Ok(None);
        };
        let Some(value) = value.as_bool() else {
            return Err(format!("input schema {name} must be a boolean"));
        };
        Ok(Some(value))
    }

    fn unsigned_integer(&mut self, name: &str) -> Result<Option<u64>, String> {
        let Some(value) = self.0.remove(name) else {
            return Ok(None);
        };
        let Some(value) = value.as_u64() else {
            return Err(format!("input schema {name} must be an unsigned integer"));
        };
        Ok(Some(value))
    }

    fn integer(&mut self, name: &str) -> Result<Option<i64>, String> {
        let Some(value) = self.0.remove(name) else {
            return Ok(None);
        };
        let Some(value) = value.as_i64() else {
            return Err(format!("input schema {name} must be an integer"));
        };
        Ok(Some(value))
    }
}

struct JsonSchemaNestedReader<'a>(&'a mut Map<String, Value>);

impl JsonSchemaNestedReader<'_> {
    fn strings(&mut self, name: &str) -> Result<Vec<String>, String> {
        let Some(value) = self.0.remove(name) else {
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
        let Some(value) = self.0.remove(name) else {
            return Ok(BTreeMap::new());
        };
        let Value::Object(values) = value else {
            return Err("input schema properties must be an object".to_string());
        };
        let mut schemas = BTreeMap::new();
        for (name, value) in values {
            schemas.insert(name, JsonSchemaParser::parse_unvalidated(value)?);
        }
        Ok(schemas)
    }

    fn schema(&mut self, name: &str) -> Result<Option<JsonSchema>, String> {
        let Some(value) = self.0.remove(name) else {
            return Ok(None);
        };
        Ok(Some(JsonSchemaParser::parse_unvalidated(value)?))
    }

    fn alternatives(&mut self) -> Result<Vec<JsonSchema>, String> {
        let value = match self.0.remove("oneOf") {
            Some(value) => Some(value),
            None => self.0.remove("anyOf"),
        };
        let Some(value) = value else {
            return Ok(Vec::new());
        };
        let Value::Array(values) = value else {
            return Err("input schema oneOf must be an array".to_string());
        };
        let mut schemas = Vec::with_capacity(values.len());
        for value in values {
            schemas.push(JsonSchemaParser::parse_unvalidated(value)?);
        }
        Ok(schemas)
    }
}
