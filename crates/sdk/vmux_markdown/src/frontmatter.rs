use std::ops::Range;

use bounds::FrontmatterBounds;
use yaml::{ParsedEntry, YamlCollector};

pub use edit::{FrontmatterEdit, FrontmatterEditError, FrontmatterEditor};

mod bounds;
mod edit;
#[cfg(test)]
mod tests;
mod yaml;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PropertyKind {
    #[default]
    Text,
    Number,
    Checkbox,
    Date,
    List,
    Link,
    Tags,
}

impl PropertyKind {
    fn infer(key: &str, plain: Option<&str>, values: &[String], is_list: bool) -> Self {
        if key.eq_ignore_ascii_case("tag") || key.eq_ignore_ascii_case("tags") {
            return Self::Tags;
        }
        if is_list {
            return Self::List;
        }
        if let Some(raw) = plain {
            let trimmed = raw.trim();
            if matches!(trimmed.to_ascii_lowercase().as_str(), "true" | "false") {
                return Self::Checkbox;
            }
            if !trimmed.is_empty() && trimmed.parse::<f64>().is_ok() {
                return Self::Number;
            }
        }
        if values.first().is_some_and(|value| Self::is_iso_date(value)) {
            return Self::Date;
        }
        if values
            .first()
            .is_some_and(|value| value.starts_with("[[") && value.ends_with("]]"))
        {
            return Self::Link;
        }
        Self::Text
    }

    fn is_iso_date(value: &str) -> bool {
        let bytes = value.as_bytes();
        bytes.len() >= 10
            && bytes[4] == b'-'
            && bytes[7] == b'-'
            && bytes[..4].iter().all(u8::is_ascii_digit)
            && bytes[5..7].iter().all(u8::is_ascii_digit)
            && bytes[8..10].iter().all(u8::is_ascii_digit)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrontmatterProperty {
    pub key: String,
    pub kind: PropertyKind,
    pub values: Vec<String>,
    pub start: usize,
    pub end: usize,
}

impl FrontmatterProperty {
    fn from_entry(
        entry: &ParsedEntry,
        next_key_line: Option<usize>,
        bounds: &FrontmatterBounds,
        line_starts: &[usize],
        editable: bool,
    ) -> Option<Self> {
        let key = entry.key.trim();
        if key.is_empty() {
            return None;
        }
        let (start, end) = if editable {
            let start = line_starts
                .get(entry.key_line.saturating_sub(1))
                .copied()
                .unwrap_or(bounds.yaml_start);
            let end = next_key_line
                .map(|line| line.saturating_sub(1))
                .and_then(|line| line_starts.get(line).copied())
                .unwrap_or(bounds.yaml_end);
            (start, end)
        } else {
            (bounds.yaml_start, bounds.yaml_start)
        };
        let kind = PropertyKind::infer(
            key,
            entry.plain_scalar.as_deref(),
            &entry.values,
            entry.is_list,
        );
        let mut values = entry.values.clone();
        if kind == PropertyKind::Tags {
            values = values
                .into_iter()
                .map(|value| value.trim_start_matches('#').to_string())
                .filter(|value| !value.is_empty())
                .collect();
        }
        Some(Self {
            key: key.to_string(),
            kind,
            values,
            start,
            end,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontmatterSlot {
    Missing,
    Uneditable,
    Span {
        start: usize,
        end: usize,
        present: bool,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrontmatterMetadata {
    pub title: String,
    pub aliases: Vec<String>,
    pub properties: Vec<FrontmatterProperty>,
    pub title_line: Option<u32>,
    pub body_offset: usize,
    pub block_range: Option<Range<usize>>,
    pub content_end: Option<usize>,
    pub editable: bool,
}

impl FrontmatterMetadata {
    pub fn parse(source: &str) -> Self {
        let Some(bounds) = FrontmatterBounds::detect(source) else {
            return Self::default();
        };
        let yaml = source
            .get(bounds.yaml_start..bounds.yaml_end)
            .unwrap_or_default();
        let (entries, yaml_valid) = YamlCollector::parse_entries(yaml);
        let yaml_line_starts = bounds.line_starts(yaml);
        let editable = Self::is_block_editable(yaml, &entries, yaml_valid);
        let mut title = String::new();
        let mut aliases = Vec::new();
        let mut properties = Vec::new();
        let mut title_line = None;
        for (index, entry) in entries.iter().enumerate() {
            let next_line = entries.get(index + 1).map(|next| next.key_line);
            let Some(property) = FrontmatterProperty::from_entry(
                entry,
                next_line,
                &bounds,
                &yaml_line_starts,
                editable,
            ) else {
                continue;
            };
            if title.is_empty() && property.key.eq_ignore_ascii_case("title") {
                title = property.values.first().cloned().unwrap_or_default();
                title_line = Some(entry.key_line as u32);
            }
            if property.key.eq_ignore_ascii_case("alias")
                || property.key.eq_ignore_ascii_case("aliases")
            {
                aliases.extend(property.values.iter().cloned());
            }
            properties.push(property);
        }
        Self {
            title,
            aliases,
            properties,
            title_line,
            body_offset: bounds.body_offset,
            block_range: Some(bounds.block_range),
            content_end: Some(bounds.yaml_end),
            editable,
        }
    }

    pub fn property_slot(&self, key: &str) -> FrontmatterSlot {
        let Some(content_end) = self.content_end else {
            return FrontmatterSlot::Missing;
        };
        if !self.editable {
            return FrontmatterSlot::Uneditable;
        }
        let key = key.trim();
        if !key.is_empty() {
            for property in &self.properties {
                if property.key.eq_ignore_ascii_case(key) {
                    return FrontmatterSlot::Span {
                        start: property.start,
                        end: property.end,
                        present: true,
                    };
                }
            }
        }
        FrontmatterSlot::Span {
            start: content_end,
            end: content_end,
            present: false,
        }
    }

    fn is_block_editable(yaml: &str, entries: &[ParsedEntry], yaml_valid: bool) -> bool {
        if !yaml_valid {
            return false;
        }
        let trimmed = yaml.trim_start();
        if trimmed.starts_with('{') || trimmed.starts_with('[') {
            return false;
        }
        entries
            .windows(2)
            .all(|pair| pair[0].key_line < pair[1].key_line)
    }
}
