use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::{JsonSchema, JsonSchemaError as E, JsonSchemaType, Present};

pub(super) struct UnvalidatedJsonSchema(pub(super) JsonSchema);

impl TryFrom<Value> for UnvalidatedJsonSchema {
    type Error = E;

    fn try_from(value: Value) -> Result<Self, Self::Error> {
        let Value::Object(mut fields) = value else {
            return Err(E::SchemaMustBeObject);
        };
        let take_string = |fields: &mut Map<String, Value>, name: &'static str| {
            let Some(value) = fields.remove(name) else {
                return Ok(None);
            };
            let label = if name == "$ref" { "reference" } else { name };
            value
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| E::ExpectedStringField(label.to_string()))
                .map(Some)
        };
        let take_u64 = |fields: &mut Map<String, Value>, name: &'static str| {
            fields
                .remove(name)
                .map(|value| value.as_u64().ok_or(E::ExpectedUnsignedIntField(name)))
                .transpose()
        };
        let take_i64 = |fields: &mut Map<String, Value>, name: &'static str| {
            fields
                .remove(name)
                .map(|value| value.as_i64().ok_or(E::ExpectedIntField(name)))
                .transpose()
        };
        let schema_type = match fields.remove("type") {
            None => None,
            Some(value) => Some(JsonSchemaType::try_from(SchemaTypeValue(value))?),
        };
        let mut schema = JsonSchema {
            schema_type: Present(schema_type),
            ..JsonSchema::default()
        };
        schema.description = take_string(&mut fields, "description")?;
        schema.required = Vec::<String>::try_from(StringListField(&mut fields, "required"))?;
        schema.properties =
            BTreeMap::<String, JsonSchema>::try_from(SchemaMapField(&mut fields, "properties"))?;
        schema.additional_properties = fields
            .remove("additionalProperties")
            .map(|value| {
                value
                    .as_bool()
                    .ok_or(E::ExpectedBooleanField("additionalProperties"))
            })
            .transpose()?
            .unwrap_or_default();
        schema.definitions =
            BTreeMap::<String, JsonSchema>::try_from(SchemaMapField(&mut fields, "$defs"))?;
        schema.values = Vec::<String>::try_from(StringListField(&mut fields, "enum"))?;
        schema.min_length = take_u64(&mut fields, "minLength")?;
        schema.max_length = take_u64(&mut fields, "maxLength")?;
        schema.minimum = take_i64(&mut fields, "minimum")?;
        schema.maximum = take_i64(&mut fields, "maximum")?;
        schema.items = Present(
            fields
                .remove("items")
                .map(|item| Self::try_from(item).map(|parsed| Box::new(parsed.0)))
                .transpose()?,
        );
        schema.min_items = take_u64(&mut fields, "minItems")?;
        schema.max_items = take_u64(&mut fields, "maxItems")?;
        schema.one_of = Vec::<JsonSchema>::try_from(AlternativesField(&mut fields, "oneOf"))?;
        schema.any_of = Vec::<JsonSchema>::try_from(AlternativesField(&mut fields, "anyOf"))?;
        schema.reference = take_string(&mut fields, "$ref")?;
        schema.constant = take_string(&mut fields, "const")?;
        if let Some(name) = fields.keys().next() {
            return Err(E::UnsupportedKeyword(name.clone()));
        }
        Ok(Self(schema))
    }
}

struct SchemaTypeValue(Value);

impl TryFrom<SchemaTypeValue> for JsonSchemaType {
    type Error = E;

    fn try_from(input: SchemaTypeValue) -> Result<Self, Self::Error> {
        let Some(value) = input.0.as_str() else {
            return Err(E::ExpectedStringField("type".to_string()));
        };
        match value {
            "object" => Ok(Self::Object),
            "string" => Ok(Self::String),
            "integer" => Ok(Self::Integer),
            "number" => Ok(Self::Number),
            "boolean" => Ok(Self::Boolean),
            "array" => Ok(Self::Array),
            _ => Err(E::UnsupportedType(value.to_string())),
        }
    }
}

struct StringListField<'a>(&'a mut Map<String, Value>, &'static str);

impl TryFrom<StringListField<'_>> for Vec<String> {
    type Error = E;

    fn try_from(input: StringListField<'_>) -> Result<Self, Self::Error> {
        let Some(value) = input.0.remove(input.1) else {
            return Ok(Self::new());
        };
        let Value::Array(values) = value else {
            return Err(E::ExpectedArrayField(None));
        };
        let mut strings = Self::with_capacity(values.len());
        for value in values {
            let Value::String(value) = value else {
                return Err(E::ExpectedStringArrayValues);
            };
            strings.push(value);
        }
        Ok(strings)
    }
}

struct SchemaMapField<'a>(&'a mut Map<String, Value>, &'static str);

impl TryFrom<SchemaMapField<'_>> for BTreeMap<String, JsonSchema> {
    type Error = E;

    fn try_from(input: SchemaMapField<'_>) -> Result<Self, Self::Error> {
        let Some(value) = input.0.remove(input.1) else {
            return Ok(Self::new());
        };
        let Value::Object(values) = value else {
            return Err(E::ExpectedPropertiesObject);
        };
        let mut schemas = Self::new();
        for (name, value) in values {
            schemas.insert(name, UnvalidatedJsonSchema::try_from(value)?.0);
        }
        Ok(schemas)
    }
}

struct AlternativesField<'a>(&'a mut Map<String, Value>, &'static str);

impl TryFrom<AlternativesField<'_>> for Vec<JsonSchema> {
    type Error = E;

    fn try_from(input: AlternativesField<'_>) -> Result<Self, Self::Error> {
        let Some(value) = input.0.remove(input.1) else {
            return Ok(Self::new());
        };
        let Value::Array(values) = value else {
            return Err(E::ExpectedArrayField(Some(input.1)));
        };
        let mut schemas = Self::with_capacity(values.len());
        for value in values {
            schemas.push(UnvalidatedJsonSchema::try_from(value)?.0);
        }
        Ok(schemas)
    }
}
