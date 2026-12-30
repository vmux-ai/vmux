use serde::Deserialize;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
pub enum JsonSchemaType {
    Object,
    String,
    Integer,
    Number,
    Boolean,
    Array,
}

impl From<JsonSchemaType> for &'static str {
    fn from(value: JsonSchemaType) -> Self {
        match value {
            JsonSchemaType::Object => "object",
            JsonSchemaType::String => "string",
            JsonSchemaType::Integer => "integer",
            JsonSchemaType::Number => "number",
            JsonSchemaType::Boolean => "boolean",
            JsonSchemaType::Array => "array",
        }
    }
}
