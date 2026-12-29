use std::error::Error;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JsonSchemaError {
    SchemaMustBeObject,
    UnsupportedKeyword(String),
    UnsupportedType(String),
    ExpectedStringField(String),
    ExpectedBooleanField(&'static str),
    ExpectedUnsignedIntField(&'static str),
    ExpectedIntField(&'static str),
    ExpectedArrayField(Option<&'static str>),
    ExpectedStringArrayValues,
    ExpectedPropertiesObject,
    MaxDepthExceeded,
    MaxValidationDepthExceeded,
    ArrayItemsRequired,
    EmptySchema,
    NestedDefinitionsUnsupported,
    UnsupportedReference(String),
    CyclicReference(String),
    UnknownReference(String),
    OneOfMismatch,
    AnyOfMismatch,
    MinItems(u64),
    MaxItems(u64),
    MissingRequired(String),
    UnknownArgument(String),
    TypeMismatch(String),
    MinLength(u64),
    MaxLength(u64),
    Minimum(i64),
    Maximum(i64),
    NonFiniteNumber,
    InvalidProperty { name: String, detail: String },
    InvalidItem { index: usize, detail: String },
}

impl fmt::Display for JsonSchemaError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SchemaMustBeObject => formatter.write_str("input schema must be an object"),
            Self::UnsupportedKeyword(name) => {
                write!(formatter, "unsupported input schema keyword: {name}")
            }
            Self::UnsupportedType(value) => {
                write!(formatter, "unsupported input schema type: {value}")
            }
            Self::ExpectedStringField(label) => {
                write!(formatter, "input schema {label} must be a string")
            }
            Self::ExpectedBooleanField(name) => {
                write!(formatter, "input schema {name} must be a boolean")
            }
            Self::ExpectedUnsignedIntField(name) => {
                write!(formatter, "input schema {name} must be an unsigned integer")
            }
            Self::ExpectedIntField(name) => {
                write!(formatter, "input schema {name} must be an integer")
            }
            Self::ExpectedArrayField(Some(name)) => {
                write!(formatter, "input schema {name} must be an array")
            }
            Self::ExpectedArrayField(None) => {
                formatter.write_str("input schema value must be an array")
            }
            Self::ExpectedStringArrayValues => {
                formatter.write_str("input schema array values must be strings")
            }
            Self::ExpectedPropertiesObject => {
                formatter.write_str("input schema properties must be an object")
            }
            Self::MaxDepthExceeded => {
                formatter.write_str("input schema exceeds maximum nesting depth")
            }
            Self::MaxValidationDepthExceeded => {
                formatter.write_str("input exceeds maximum validation depth")
            }
            Self::ArrayItemsRequired => formatter.write_str("array input schema must define items"),
            Self::EmptySchema => {
                formatter.write_str("input schema must define a type or schema keyword")
            }
            Self::NestedDefinitionsUnsupported => {
                formatter.write_str("nested $defs definitions are not supported")
            }
            Self::UnsupportedReference(reference) => {
                write!(formatter, "unsupported input schema reference: {reference}")
            }
            Self::CyclicReference(reference) => {
                write!(formatter, "cyclic input schema reference: {reference}")
            }
            Self::UnknownReference(reference) => {
                write!(formatter, "unknown input schema reference: {reference}")
            }
            Self::OneOfMismatch => formatter.write_str("must match exactly one input shape"),
            Self::AnyOfMismatch => formatter.write_str("must match at least one input shape"),
            Self::MinItems(minimum) => write!(formatter, "must contain at least {minimum} items"),
            Self::MaxItems(maximum) => write!(formatter, "must contain at most {maximum} items"),
            Self::MissingRequired(name) => write!(formatter, "{name} is required"),
            Self::UnknownArgument(name) => write!(formatter, "unknown argument {name}"),
            Self::TypeMismatch(expected) => write!(formatter, "expected {expected}"),
            Self::MinLength(minimum) => {
                write!(formatter, "must contain at least {minimum} characters")
            }
            Self::MaxLength(maximum) => {
                write!(formatter, "must contain at most {maximum} characters")
            }
            Self::Minimum(minimum) => write!(formatter, "must be at least {minimum}"),
            Self::Maximum(maximum) => write!(formatter, "must be at most {maximum}"),
            Self::NonFiniteNumber => formatter.write_str("must be a finite number"),
            Self::InvalidProperty { name, detail } => write!(formatter, "{name}: {detail}"),
            Self::InvalidItem { index, detail } => write!(formatter, "item {index}: {detail}"),
        }
    }
}

impl Error for JsonSchemaError {}
