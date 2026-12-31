use std::ptr;

use serde_json::{Map, Value};

use super::{JsonSchema, JsonSchemaError as E, JsonSchemaType};

const MAX_SCHEMA_DEPTH: usize = 64;

pub(super) struct DefinitionValidation<'a, 'b> {
    pub(super) root: &'a JsonSchema,
    pub(super) schema: &'a JsonSchema,
    pub(super) active_refs: &'b mut Vec<&'a str>,
    pub(super) depth: usize,
}

impl TryFrom<DefinitionValidation<'_, '_>> for () {
    type Error = E;

    fn try_from(input: DefinitionValidation<'_, '_>) -> Result<Self, Self::Error> {
        let DefinitionValidation {
            root,
            schema,
            active_refs,
            depth,
        } = input;
        if depth > MAX_SCHEMA_DEPTH {
            return Err(E::MaxDepthExceeded);
        }
        if schema.schema_type.0 == Some(JsonSchemaType::Array) && schema.items.0.is_none() {
            return Err(E::ArrayItemsRequired);
        }
        if schema.schema_type.0.is_none()
            && schema.one_of.is_empty()
            && schema.any_of.is_empty()
            && schema.properties.is_empty()
            && schema.required.is_empty()
            && schema.reference.is_none()
            && schema.constant.is_none()
            && schema.values.is_empty()
            && schema.description.is_none()
        {
            return Err(E::EmptySchema);
        }
        Self::try_from(RefChainValidation {
            root,
            schema,
            active_refs: &mut *active_refs,
            depth,
        })?;
        for property in schema.properties.values() {
            Self::try_from(DefinitionValidation {
                root,
                schema: property,
                active_refs: &mut Vec::new(),
                depth: depth + 1,
            })?;
        }
        if ptr::eq(schema, root) {
            for (name, definition) in &schema.definitions {
                Self::try_from(DefinitionValidation {
                    root,
                    schema: definition,
                    active_refs: &mut vec![name.as_str()],
                    depth: depth + 1,
                })?;
            }
        } else if !schema.definitions.is_empty() {
            return Err(E::NestedDefinitionsUnsupported);
        }
        if let Some(items) = &schema.items.0 {
            Self::try_from(DefinitionValidation {
                root,
                schema: items,
                active_refs: &mut Vec::new(),
                depth: depth + 1,
            })?;
        }
        for branch in schema.one_of.iter().chain(&schema.any_of) {
            Self::try_from(DefinitionValidation {
                root,
                schema: branch,
                active_refs: &mut *active_refs,
                depth: depth + 1,
            })?;
        }
        Ok(())
    }
}

struct RefChainValidation<'a, 'b> {
    root: &'a JsonSchema,
    schema: &'a JsonSchema,
    active_refs: &'b mut Vec<&'a str>,
    depth: usize,
}

impl TryFrom<RefChainValidation<'_, '_>> for () {
    type Error = E;

    fn try_from(input: RefChainValidation<'_, '_>) -> Result<Self, Self::Error> {
        let RefChainValidation {
            root,
            schema,
            active_refs,
            depth,
        } = input;
        if depth > MAX_SCHEMA_DEPTH {
            return Err(E::MaxDepthExceeded);
        }
        let Some(reference) = schema.reference.as_deref() else {
            return Ok(());
        };
        let name = reference
            .strip_prefix("#/$defs/")
            .ok_or_else(|| E::UnsupportedReference(reference.to_string()))?;
        if active_refs.contains(&name) {
            return Err(E::CyclicReference(reference.to_string()));
        }
        let target = root
            .definitions
            .get(name)
            .ok_or_else(|| E::UnknownReference(reference.to_string()))?;
        active_refs.push(name);
        let mut result = Self::try_from(RefChainValidation {
            root,
            schema: target,
            active_refs: &mut *active_refs,
            depth: depth + 1,
        });
        for branch in target.one_of.iter().chain(&target.any_of) {
            if result.is_err() {
                break;
            }
            result = Self::try_from(RefChainValidation {
                root,
                schema: branch,
                active_refs: &mut *active_refs,
                depth: depth + 1,
            });
        }
        active_refs.pop();
        result
    }
}

pub(super) struct ValueValidation<'a, 'b> {
    pub(super) root: &'a JsonSchema,
    pub(super) schema: &'a JsonSchema,
    pub(super) value: &'a Value,
    pub(super) active_refs: &'b mut Vec<&'a str>,
    pub(super) depth: usize,
}

impl TryFrom<ValueValidation<'_, '_>> for () {
    type Error = E;

    fn try_from(input: ValueValidation<'_, '_>) -> Result<Self, Self::Error> {
        let ValueValidation {
            root,
            schema,
            value,
            active_refs,
            depth,
        } = input;
        if depth > MAX_SCHEMA_DEPTH {
            return Err(E::MaxValidationDepthExceeded);
        }
        if let Some(reference) = schema.reference.as_deref() {
            let name = reference
                .strip_prefix("#/$defs/")
                .ok_or_else(|| E::UnsupportedReference(reference.to_string()))?;
            if active_refs.contains(&name) {
                return Err(E::CyclicReference(reference.to_string()));
            }
            let target = root
                .definitions
                .get(name)
                .ok_or_else(|| E::UnknownReference(reference.to_string()))?;
            active_refs.push(name);
            let result = Self::try_from(ValueValidation {
                root,
                schema: target,
                value,
                active_refs: &mut *active_refs,
                depth: depth + 1,
            });
            active_refs.pop();
            result?;
        }
        Self::try_from(ScalarValidation { schema, value })?;
        if let Some(values) = value.as_array() {
            Self::try_from(ArrayValidation {
                root,
                schema,
                values,
                depth,
            })?;
        }
        if let Some(object) = value.as_object() {
            Self::try_from(ObjectValidation {
                root,
                schema,
                object,
                depth,
            })?;
        }
        if !schema.one_of.is_empty() {
            let mut matches = 0usize;
            for branch in &schema.one_of {
                if Self::try_from(ValueValidation {
                    root,
                    schema: branch,
                    value,
                    active_refs: &mut *active_refs,
                    depth: depth + 1,
                })
                .is_ok()
                {
                    matches += 1;
                }
            }
            if matches != 1 {
                return Err(E::OneOfMismatch);
            }
        }
        if !schema.any_of.is_empty() {
            let mut matched = false;
            for branch in &schema.any_of {
                if Self::try_from(ValueValidation {
                    root,
                    schema: branch,
                    value,
                    active_refs: &mut *active_refs,
                    depth: depth + 1,
                })
                .is_ok()
                {
                    matched = true;
                    break;
                }
            }
            if !matched {
                return Err(E::AnyOfMismatch);
            }
        }
        Ok(())
    }
}

struct ArrayValidation<'a> {
    root: &'a JsonSchema,
    schema: &'a JsonSchema,
    values: &'a [Value],
    depth: usize,
}

impl TryFrom<ArrayValidation<'_>> for () {
    type Error = E;

    fn try_from(input: ArrayValidation<'_>) -> Result<Self, Self::Error> {
        let ArrayValidation {
            root,
            schema,
            values,
            depth,
        } = input;
        if let Some(minimum) = schema.min_items
            && (values.len() as u64) < minimum
        {
            return Err(E::MinItems(minimum));
        }
        if let Some(maximum) = schema.max_items
            && (values.len() as u64) > maximum
        {
            return Err(E::MaxItems(maximum));
        }
        if let Some(items) = &schema.items.0 {
            for (index, value) in values.iter().enumerate() {
                Self::try_from(ValueValidation {
                    root,
                    schema: items,
                    value,
                    active_refs: &mut Vec::new(),
                    depth: depth + 1,
                })
                .map_err(|error| E::InvalidItem {
                    index,
                    detail: error.to_string(),
                })?;
            }
        }
        Ok(())
    }
}

struct ObjectValidation<'a> {
    root: &'a JsonSchema,
    schema: &'a JsonSchema,
    object: &'a Map<String, Value>,
    depth: usize,
}

impl TryFrom<ObjectValidation<'_>> for () {
    type Error = E;

    fn try_from(input: ObjectValidation<'_>) -> Result<Self, Self::Error> {
        let ObjectValidation {
            root,
            schema,
            object,
            depth,
        } = input;
        for required in &schema.required {
            if !object.contains_key(required) {
                return Err(E::MissingRequired(required.clone()));
            }
        }
        let enforces_object_shape = schema.schema_type.0 == Some(JsonSchemaType::Object)
            || !schema.properties.is_empty()
            || !schema.required.is_empty();
        if enforces_object_shape && !schema.additional_properties {
            for name in object.keys() {
                if !schema.properties.contains_key(name) {
                    return Err(E::UnknownArgument(name.clone()));
                }
            }
        }
        for (name, property) in &schema.properties {
            if let Some(value) = object.get(name) {
                Self::try_from(ValueValidation {
                    root,
                    schema: property,
                    value,
                    active_refs: &mut Vec::new(),
                    depth: depth + 1,
                })
                .map_err(|error| E::InvalidProperty {
                    name: name.clone(),
                    detail: error.to_string(),
                })?;
            }
        }
        Ok(())
    }
}

struct ScalarValidation<'a> {
    schema: &'a JsonSchema,
    value: &'a Value,
}

impl TryFrom<ScalarValidation<'_>> for () {
    type Error = E;

    fn try_from(input: ScalarValidation<'_>) -> Result<Self, Self::Error> {
        let ScalarValidation { schema, value } = input;
        if let Some(schema_type) = schema.schema_type.0 {
            let matches = match schema_type {
                JsonSchemaType::Object => value.is_object(),
                JsonSchemaType::String => value.is_string(),
                JsonSchemaType::Integer => value.as_i64().is_some() || value.as_u64().is_some(),
                JsonSchemaType::Number => value.is_number(),
                JsonSchemaType::Boolean => value.is_boolean(),
                JsonSchemaType::Array => value.is_array(),
            };
            if !matches {
                return Err(E::TypeMismatch(
                    <&'static str>::from(schema_type).to_string(),
                ));
            }
        }
        if let Some(constant) = schema
            .constant
            .as_deref()
            .filter(|c| value.as_str() != Some(*c))
        {
            return Err(E::TypeMismatch(constant.to_string()));
        }
        if !schema.values.is_empty()
            && !value
                .as_str()
                .is_some_and(|v| schema.values.iter().any(|a| a == v))
        {
            return Err(E::TypeMismatch(format!(
                "one of {}",
                schema.values.join(", ")
            )));
        }
        if let Some(text) = value.as_str() {
            let len = text.chars().count() as u64;
            if let Some(min) = schema.min_length.filter(|&m| len < m) {
                return Err(E::MinLength(min));
            }
            if let Some(max) = schema.max_length.filter(|&m| len > m) {
                return Err(E::MaxLength(max));
            }
        }
        if let Some(n) = value.as_i64() {
            if let Some(min) = schema.minimum.filter(|&m| n < m) {
                return Err(E::Minimum(min));
            }
            if let Some(max) = schema.maximum.filter(|&m| n > m) {
                return Err(E::Maximum(max));
            }
        } else if value.as_u64().is_some() {
            if let Some(max) = schema.maximum {
                return Err(E::Maximum(max));
            }
        } else if let Some(n) = value.as_f64() {
            if !n.is_finite() {
                return Err(E::NonFiniteNumber);
            }
            if let Some(min) = schema.minimum.filter(|&m| n < m as f64) {
                return Err(E::Minimum(min));
            }
            if let Some(max) = schema.maximum.filter(|&m| n > m as f64) {
                return Err(E::Maximum(max));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod object_shape_tests {
    use super::super::{JsonSchemaValueCheck, Present};
    use super::*;
    use serde_json::json;
    use std::collections::BTreeMap;

    #[test]
    fn allows_objects_under_one_of_ref_and_untyped_schemas() {
        let string_schema = JsonSchema {
            schema_type: Present(Some(JsonSchemaType::String)),
            ..JsonSchema::default()
        };
        let mut branch_a = JsonSchema::from(JsonSchemaType::Object);
        branch_a
            .properties
            .insert("uuid".to_string(), string_schema.clone());
        branch_a.required.push("uuid".to_string());

        let mut branch_b = JsonSchema::from(JsonSchemaType::Object);
        branch_b.properties.insert("url".to_string(), string_schema);
        branch_b.required.push("url".to_string());

        let one_of_schema = JsonSchema {
            one_of: vec![branch_a.clone(), branch_b],
            ..JsonSchema::default()
        };
        assert!(
            <()>::try_from(JsonSchemaValueCheck(
                &one_of_schema,
                &json!({"uuid": "abc"})
            ))
            .is_ok()
        );
        assert!(
            <()>::try_from(JsonSchemaValueCheck(
                &one_of_schema,
                &json!({"url": "https://example.com"}),
            ))
            .is_ok()
        );
        assert!(
            <()>::try_from(JsonSchemaValueCheck(&one_of_schema, &json!({"unknown": 1}))).is_err()
        );

        let mut defs = BTreeMap::new();
        defs.insert("Item".to_string(), branch_a);
        let ref_schema = JsonSchema {
            reference: Some("#/$defs/Item".to_string()),
            definitions: defs,
            ..JsonSchema::default()
        };
        assert!(<()>::try_from(JsonSchemaValueCheck(&ref_schema, &json!({"uuid": "abc"}))).is_ok());
        assert!(<()>::try_from(JsonSchemaValueCheck(&ref_schema, &json!({"bad": 1}))).is_err());

        let untyped = JsonSchema {
            description: Some("any".to_string()),
            ..JsonSchema::default()
        };
        assert!(
            <()>::try_from(JsonSchemaValueCheck(&untyped, &json!({"kind": "builtin"}))).is_ok()
        );
    }
}
