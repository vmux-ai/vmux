use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::{JsonSchema, JsonSchemaError as E, JsonSchemaType};

pub(super) struct JsonSchemaParser {
    fields: Map<String, Value>,
}

impl JsonSchemaParser {
    pub(super) fn parse(value: Value) -> Result<JsonSchema, E> {
        let schema = Self::parse_unvalidated(value)?;
        schema.validate()?;
        Ok(schema)
    }

    fn parse_unvalidated(value: Value) -> Result<JsonSchema, E> {
        let Value::Object(fields) = value else {
            return Err(E::SchemaMustBeObject);
        };
        Self { fields }.finish()
    }

    fn finish(mut self) -> Result<JsonSchema, E> {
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
        schema.one_of = JsonSchemaNestedReader(&mut self.fields).alternatives("oneOf")?;
        schema.any_of = JsonSchemaNestedReader(&mut self.fields).alternatives("anyOf")?;
        schema.reference = JsonSchemaScalarReader(&mut self.fields).string("$ref")?;
        schema.constant = JsonSchemaScalarReader(&mut self.fields).string("const")?;
        if let Some(name) = self.fields.keys().next() {
            return Err(E::UnsupportedKeyword(name.clone()));
        }
        Ok(schema)
    }
}

struct JsonSchemaScalarReader<'a>(&'a mut Map<String, Value>);

impl JsonSchemaScalarReader<'_> {
    fn schema_type(&mut self) -> Result<Option<JsonSchemaType>, E> {
        let Some(value) = self.0.remove("type") else {
            return Ok(None);
        };
        let Some(value) = value.as_str() else {
            return Err(E::ExpectedStringField("type".to_string()));
        };
        let schema_type = match value {
            "object" => JsonSchemaType::Object,
            "string" => JsonSchemaType::String,
            "integer" => JsonSchemaType::Integer,
            "number" => JsonSchemaType::Number,
            "boolean" => JsonSchemaType::Boolean,
            "array" => JsonSchemaType::Array,
            _ => return Err(E::UnsupportedType(value.to_string())),
        };
        Ok(Some(schema_type))
    }

    fn string(&mut self, name: &'static str) -> Result<Option<String>, E> {
        let Some(value) = self.0.remove(name) else {
            return Ok(None);
        };
        let label = if name == "$ref" { "reference" } else { name };
        value
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| E::ExpectedStringField(label.to_string()))
            .map(Some)
    }

    fn boolean(&mut self, name: &'static str) -> Result<Option<bool>, E> {
        self.0
            .remove(name)
            .map(|v| v.as_bool().ok_or(E::ExpectedBooleanField(name)))
            .transpose()
    }

    fn unsigned_integer(&mut self, name: &'static str) -> Result<Option<u64>, E> {
        self.0
            .remove(name)
            .map(|v| v.as_u64().ok_or(E::ExpectedUnsignedIntField(name)))
            .transpose()
    }

    fn integer(&mut self, name: &'static str) -> Result<Option<i64>, E> {
        self.0
            .remove(name)
            .map(|v| v.as_i64().ok_or(E::ExpectedIntField(name)))
            .transpose()
    }
}

struct JsonSchemaNestedReader<'a>(&'a mut Map<String, Value>);

impl JsonSchemaNestedReader<'_> {
    fn strings(&mut self, name: &str) -> Result<Vec<String>, E> {
        let Some(value) = self.0.remove(name) else {
            return Ok(Vec::new());
        };
        let Value::Array(values) = value else {
            return Err(E::ExpectedArrayField(None));
        };
        let mut strings = Vec::with_capacity(values.len());
        for value in values {
            let Value::String(value) = value else {
                return Err(E::ExpectedStringArrayValues);
            };
            strings.push(value);
        }
        Ok(strings)
    }

    fn schemas(&mut self, name: &str) -> Result<BTreeMap<String, JsonSchema>, E> {
        let Some(value) = self.0.remove(name) else {
            return Ok(BTreeMap::new());
        };
        let Value::Object(values) = value else {
            return Err(E::ExpectedPropertiesObject);
        };
        let mut schemas = BTreeMap::new();
        for (name, value) in values {
            schemas.insert(name, JsonSchemaParser::parse_unvalidated(value)?);
        }
        Ok(schemas)
    }

    fn schema(&mut self, name: &str) -> Result<Option<JsonSchema>, E> {
        self.0
            .remove(name)
            .map(JsonSchemaParser::parse_unvalidated)
            .transpose()
    }

    fn alternatives(&mut self, name: &'static str) -> Result<Vec<JsonSchema>, E> {
        let Some(value) = self.0.remove(name) else {
            return Ok(Vec::new());
        };
        let Value::Array(values) = value else {
            return Err(E::ExpectedArrayField(Some(name)));
        };
        let mut schemas = Vec::with_capacity(values.len());
        for value in values {
            schemas.push(JsonSchemaParser::parse_unvalidated(value)?);
        }
        Ok(schemas)
    }
}
