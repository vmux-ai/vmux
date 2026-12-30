use std::error::Error;
use std::fmt;

use super::{FrontmatterMetadata, FrontmatterSlot, PropertyKind};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrontmatterEditError {
    PropertyExists(String),
    Uneditable,
    InvalidKey,
    InvalidNumber,
}

impl fmt::Display for FrontmatterEditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PropertyExists(key) => write!(f, "property already exists: {key}"),
            Self::Uneditable => {
                f.write_str("frontmatter format does not support inline property edits")
            }
            Self::InvalidKey => f.write_str("property name is invalid"),
            Self::InvalidNumber => f.write_str("number property requires a valid number"),
        }
    }
}

impl Error for FrontmatterEditError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontmatterEdit<'a> {
    pub original_key: &'a str,
    pub key: &'a str,
    pub kind: PropertyKind,
    pub values: &'a [String],
    pub remove: bool,
}

#[derive(Clone, Copy)]
pub struct FrontmatterEditor<'a>(&'a str);

impl<'a> From<&'a str> for FrontmatterEditor<'a> {
    fn from(source: &'a str) -> Self {
        Self(source)
    }
}

impl FrontmatterEditor<'_> {
    pub fn apply(&self, edit: &FrontmatterEdit<'_>) -> Result<String, FrontmatterEditError> {
        let text = self.0;
        let original = edit.original_key.trim();
        let key = edit.key.trim();
        let metadata = FrontmatterMetadata::parse(text);
        let has_property = metadata
            .properties
            .iter()
            .any(|property| property.key.eq_ignore_ascii_case(key));
        if !edit.remove && !original.eq_ignore_ascii_case(key) && has_property {
            return Err(FrontmatterEditError::PropertyExists(key.to_string()));
        }
        let (start, end, present) = match FrontmatterSlot::from((&metadata, original)) {
            FrontmatterSlot::Missing => {
                if edit.remove {
                    return Ok(text.to_string());
                }
                let source = String::try_from(PropertySource(edit))?;
                return Ok(format!("---\n{source}---\n\n{text}"));
            }
            FrontmatterSlot::Uneditable => {
                return Err(FrontmatterEditError::Uneditable);
            }
            FrontmatterSlot::Span {
                start,
                end,
                present,
            } => (start, end, present),
        };
        if !present && edit.remove {
            return Ok(text.to_string());
        }
        let mut output = text.to_string();
        if edit.remove {
            output.replace_range(start..end, "");
            return Ok(output);
        }
        let source = String::try_from(PropertySource(edit))?;
        output.replace_range(start..end, &source);
        Ok(output)
    }
}

struct PropertySource<'a>(&'a FrontmatterEdit<'a>);

impl TryFrom<PropertySource<'_>> for String {
    type Error = FrontmatterEditError;

    fn try_from(source: PropertySource<'_>) -> Result<Self, Self::Error> {
        let edit = source.0;
        let key = edit.key.trim();
        if key.is_empty()
            || key.len() > 100
            || key.contains([':', '\r', '\n'])
            || key.starts_with(['-', '#'])
        {
            return Err(FrontmatterEditError::InvalidKey);
        }
        let quote = |value: &str| {
            let escaped = value
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace(['\r', '\n'], " ");
            format!("\"{escaped}\"")
        };
        let mut clean = Vec::new();
        for value in edit.values {
            let value = value.trim().replace(['\r', '\n'], " ");
            if !value.is_empty() {
                clean.push(value);
            }
        }
        match edit.kind {
            PropertyKind::Tags | PropertyKind::List => {
                if clean.is_empty() {
                    return Ok(format!("{key}: []\n"));
                }
                let mut rendered = format!("{key}:\n");
                for value in &clean {
                    rendered.push_str(&format!("  - {}\n", quote(value)));
                }
                Ok(rendered)
            }
            PropertyKind::Checkbox => {
                let checked = clean
                    .first()
                    .is_some_and(|value| value.eq_ignore_ascii_case("true"));
                Ok(format!("{key}: {checked}\n"))
            }
            PropertyKind::Number => {
                let value = clean.first().map(String::as_str).unwrap_or("0");
                if value.parse::<f64>().is_err() {
                    return Err(FrontmatterEditError::InvalidNumber);
                }
                Ok(format!("{key}: {value}\n"))
            }
            PropertyKind::Link => {
                let value = clean.first().cloned().unwrap_or_default();
                let value =
                    if value.is_empty() || (value.starts_with("[[") && value.ends_with("]]")) {
                        value
                    } else {
                        format!("[[{value}]]")
                    };
                Ok(format!("{key}: {}\n", quote(&value)))
            }
            PropertyKind::Date | PropertyKind::Text => {
                let value = clean.first().map(String::as_str).unwrap_or_default();
                Ok(format!("{key}: {}\n", quote(value)))
            }
        }
    }
}
