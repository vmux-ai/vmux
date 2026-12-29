use std::error::Error;
use std::fmt;

use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsPathError {
    Empty,
    EmptySegment { path: String },
    MissingFieldName { segment: String },
    UnexpectedTrailingText { segment: String, rest: String },
    UnclosedBracket { segment: String },
    InvalidIndex { segment: String, index: String },
    UnknownPath(String),
    NotAnObject(String),
    NotAnArray { path: String, index: usize },
}

impl fmt::Display for SettingsPathError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => formatter.write_str("empty settings path"),
            Self::EmptySegment { path } => write!(formatter, "empty segment in path: {path}"),
            Self::MissingFieldName { segment } => {
                write!(formatter, "missing field name before '[' in {segment}")
            }
            Self::UnexpectedTrailingText { segment, rest } => {
                write!(formatter, "unexpected text after ']' in {segment}: {rest}")
            }
            Self::UnclosedBracket { segment } => write!(formatter, "unclosed '[' in {segment}"),
            Self::InvalidIndex { segment, index } => {
                write!(formatter, "non-integer index '[{index}]' in {segment}")
            }
            Self::UnknownPath(path) => write!(formatter, "unknown setting path: {path}"),
            Self::NotAnObject(path) => {
                write!(formatter, "cannot index field on non-object at {path}")
            }
            Self::NotAnArray { path, index } => {
                write!(
                    formatter,
                    "cannot index by [{index}] on non-array at {path}"
                )
            }
        }
    }
}

impl Error for SettingsPathError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsPathStep {
    Field(String),
    Index(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsPath(pub Vec<SettingsPathStep>);

impl TryFrom<&str> for SettingsPath {
    type Error = SettingsPathError;

    fn try_from(path: &str) -> Result<Self, Self::Error> {
        if path.is_empty() {
            return Err(SettingsPathError::Empty);
        }
        let mut out = Vec::new();
        for raw in path.split('.') {
            if raw.is_empty() {
                return Err(SettingsPathError::EmptySegment {
                    path: path.to_string(),
                });
            }
            let (name, mut rest) = match raw.find('[') {
                Some(open) => raw.split_at_checked(open).unwrap_or((raw, "")),
                None => (raw, ""),
            };
            if name.is_empty() {
                return Err(SettingsPathError::MissingFieldName {
                    segment: raw.to_string(),
                });
            }
            out.push(SettingsPathStep::Field(name.to_string()));
            while !rest.is_empty() {
                let Some(after_open) = rest.strip_prefix('[') else {
                    return Err(SettingsPathError::UnexpectedTrailingText {
                        segment: raw.to_string(),
                        rest: rest.to_string(),
                    });
                };
                let (idx_str, after_close) = after_open.split_once(']').ok_or_else(|| {
                    SettingsPathError::UnclosedBracket {
                        segment: raw.to_string(),
                    }
                })?;
                let idx: usize = idx_str
                    .parse()
                    .map_err(|_| SettingsPathError::InvalidIndex {
                        segment: raw.to_string(),
                        index: idx_str.to_string(),
                    })?;
                out.push(SettingsPathStep::Index(idx));
                rest = after_close;
            }
        }
        Ok(Self(out))
    }
}

impl SettingsPath {
    pub fn top_key(&self) -> Option<&str> {
        match self.0.first() {
            Some(SettingsPathStep::Field(name)) => Some(name.as_str()),
            _ => None,
        }
    }

    pub fn get<'a>(&self, root: &'a Value) -> Option<&'a Value> {
        let mut cursor = root;
        for step in &self.0 {
            cursor = match step {
                SettingsPathStep::Field(name) => cursor.get(name)?,
                SettingsPathStep::Index(idx) => cursor.get(*idx)?,
            };
        }
        Some(cursor)
    }

    pub fn set(&self, root: &mut Value, value: Value) -> Result<(), SettingsPathError> {
        let (last, parents) = self.0.split_last().ok_or(SettingsPathError::Empty)?;
        let mut cursor = root;
        let mut walked = String::new();
        for step in parents {
            match step {
                SettingsPathStep::Field(name) => {
                    if !walked.is_empty() {
                        walked.push('.');
                    }
                    walked.push_str(name);
                    cursor = cursor
                        .get_mut(name)
                        .ok_or_else(|| SettingsPathError::UnknownPath(walked.clone()))?;
                }
                SettingsPathStep::Index(idx) => {
                    walked.push_str(&format!("[{idx}]"));
                    cursor = cursor
                        .get_mut(*idx)
                        .ok_or_else(|| SettingsPathError::UnknownPath(walked.clone()))?;
                }
            }
        }
        match last {
            SettingsPathStep::Field(name) => {
                if !walked.is_empty() {
                    walked.push('.');
                }
                walked.push_str(name);
                let map = cursor
                    .as_object_mut()
                    .ok_or_else(|| SettingsPathError::NotAnObject(walked.clone()))?;
                if !map.contains_key(name) {
                    return Err(SettingsPathError::UnknownPath(walked));
                }
                map.insert(name.clone(), value);
                Ok(())
            }
            SettingsPathStep::Index(idx) => {
                walked.push_str(&format!("[{idx}]"));
                let arr = cursor
                    .as_array_mut()
                    .ok_or_else(|| SettingsPathError::NotAnArray {
                        path: walked.clone(),
                        index: *idx,
                    })?;
                if *idx >= arr.len() {
                    return Err(SettingsPathError::UnknownPath(walked));
                }
                arr[*idx] = value;
                Ok(())
            }
        }
    }
}
