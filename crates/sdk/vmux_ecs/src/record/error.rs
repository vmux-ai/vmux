use std::error::Error;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordError {
    ComponentNotRegistered,
    ComponentNotStored,
    AmbiguousComponentKey(String),
    UnknownComponent(String),
    EncodeFailed(String),
}

impl fmt::Display for RecordError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ComponentNotRegistered => formatter.write_str("component type is not registered"),
            Self::ComponentNotStored => formatter.write_str("component is not stored"),
            Self::AmbiguousComponentKey(key) => {
                write!(formatter, "ambiguous component key {key}")
            }
            Self::UnknownComponent(key) => write!(formatter, "unknown component {key}"),
            Self::EncodeFailed(detail) => formatter.write_str(detail),
        }
    }
}

impl Error for RecordError {}
