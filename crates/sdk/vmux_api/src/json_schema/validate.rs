use serde_json::{Map, Value};

use super::{JsonSchema, JsonSchemaType};

const MAX_SCHEMA_DEPTH: usize = 64;

pub(super) struct JsonSchemaDefinitionCheck<'a> {
    pub(super) root: &'a JsonSchema,
}

impl<'a> JsonSchemaDefinitionCheck<'a> {
    pub(super) fn check(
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
            && schema.any_of.is_empty()
            && schema.properties.is_empty()
            && schema.required.is_empty()
            && schema.reference.is_none()
            && schema.constant.is_none()
            && schema.values.is_empty()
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
        } else if !schema.definitions.is_empty() {
            return Err("nested $defs definitions are not supported".to_string());
        }
        if let Some(items) = &schema.items {
            self.check(items, &mut Vec::new(), depth + 1)?;
        }
        for branch in &schema.one_of {
            self.check(branch, active_refs, depth + 1)?;
        }
        for branch in &schema.any_of {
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
            for branch in target.one_of.iter().chain(&target.any_of) {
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

pub(super) struct JsonSchemaValueCheck<'a> {
    pub(super) root: &'a JsonSchema,
}

impl<'a> JsonSchemaValueCheck<'a> {
    pub(super) fn check(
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
        if !schema.any_of.is_empty() {
            let matched = schema
                .any_of
                .iter()
                .any(|branch| self.check(branch, value, active_refs, depth + 1).is_ok());
            if !matched {
                return Err("must match at least one input shape".to_string());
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
        let enforces_object_shape = schema.schema_type == Some(JsonSchemaType::Object)
            || !schema.properties.is_empty()
            || !schema.required.is_empty();
        if enforces_object_shape && !schema.additional_properties {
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

#[cfg(test)]
mod object_shape_tests {
    use super::*;
    use serde_json::json;
    use std::collections::BTreeMap;

    #[test]
    fn allows_objects_under_one_of_ref_and_untyped_schemas() {
        let mut branch_a = JsonSchema::object();
        branch_a
            .properties
            .insert("uuid".to_string(), JsonSchema::string());
        branch_a.required.push("uuid".to_string());

        let mut branch_b = JsonSchema::object();
        branch_b
            .properties
            .insert("url".to_string(), JsonSchema::string());
        branch_b.required.push("url".to_string());

        let one_of_schema = JsonSchema {
            one_of: vec![branch_a.clone(), branch_b],
            ..JsonSchema::new(None)
        };
        assert!(
            one_of_schema
                .validate_value(&json!({"uuid": "abc"}))
                .is_ok()
        );
        assert!(
            one_of_schema
                .validate_value(&json!({"url": "https://example.com"}))
                .is_ok()
        );
        assert!(
            one_of_schema
                .validate_value(&json!({"unknown": 1}))
                .is_err()
        );

        let mut defs = BTreeMap::new();
        defs.insert("Item".to_string(), branch_a);
        let ref_schema = JsonSchema {
            reference: Some("#/$defs/Item".to_string()),
            definitions: defs,
            ..JsonSchema::new(None)
        };
        assert!(ref_schema.validate_value(&json!({"uuid": "abc"})).is_ok());
        assert!(ref_schema.validate_value(&json!({"bad": 1})).is_err());

        let untyped = JsonSchema {
            description: Some("any".to_string()),
            ..JsonSchema::new(None)
        };
        assert!(untyped.validate_value(&json!({"kind": "builtin"})).is_ok());
    }
}
