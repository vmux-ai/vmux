use std::ops::Range;

use pulldown_cmark::{Event, MetadataBlockKind, Parser, Tag};
use yaml_rust2::parser::{Event as YamlEvent, MarkedEventReceiver, Parser as YamlParser};
use yaml_rust2::scanner::{Marker, TScalarStyle};

use crate::MarkdownParser;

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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrontmatterProperty {
    pub key: String,
    pub kind: PropertyKind,
    pub values: Vec<String>,
    pub start: usize,
    pub end: usize,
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

struct ParsedEntry {
    key: String,
    key_line: usize,
    is_list: bool,
    plain_scalar: Option<String>,
    values: Vec<String>,
}

#[derive(Default)]
struct YamlCollector {
    depth: usize,
    in_root_map: bool,
    saw_root_map: bool,
    in_value_seq: bool,
    has_alias: bool,
    unsupported_structure: bool,
    pending_key: Option<(String, usize)>,
    current: Option<ParsedEntry>,
    entries: Vec<ParsedEntry>,
}

impl YamlCollector {
    fn push_empty_entry(&mut self, key: String, key_line: usize, is_list: bool) {
        self.current = Some(ParsedEntry {
            key,
            key_line,
            is_list,
            plain_scalar: None,
            values: Vec::new(),
        });
    }

    fn finish_current(&mut self) {
        if let Some(entry) = self.current.take() {
            self.entries.push(entry);
        }
        self.pending_key = None;
        self.in_value_seq = false;
    }

    fn push_scalar(&mut self, value: String, style: TScalarStyle, line: usize) {
        if self.depth == 1 && self.in_root_map {
            if let Some((key, key_line)) = self.pending_key.take() {
                let plain = matches!(style, TScalarStyle::Plain).then(|| value.clone());
                let values = if value.is_empty() && matches!(style, TScalarStyle::Plain) {
                    Vec::new()
                } else {
                    vec![value]
                };
                self.entries.push(ParsedEntry {
                    key,
                    key_line,
                    is_list: false,
                    plain_scalar: plain,
                    values,
                });
            } else {
                self.pending_key = Some((value, line));
            }
            return;
        }
        if self.depth == 2
            && self.in_value_seq
            && let Some(entry) = self.current.as_mut()
            && !value.is_empty()
        {
            entry.values.push(value);
        }
    }
}

impl MarkedEventReceiver for YamlCollector {
    fn on_event(&mut self, event: YamlEvent, marker: Marker) {
        match event {
            YamlEvent::MappingStart(_, _) => {
                if self.depth == 0 {
                    self.in_root_map = true;
                    self.saw_root_map = true;
                } else if self.depth == 1 && self.in_root_map {
                    if let Some((key, key_line)) = self.pending_key.take() {
                        self.push_empty_entry(key, key_line, false);
                    } else {
                        self.unsupported_structure = true;
                    }
                }
                self.depth += 1;
            }
            YamlEvent::MappingEnd => {
                self.depth = self.depth.saturating_sub(1);
                if self.depth == 0 {
                    self.in_root_map = false;
                } else if self.depth == 1 && self.in_root_map {
                    self.finish_current();
                }
            }
            YamlEvent::SequenceStart(_, _) => {
                if self.depth == 0 {
                    self.unsupported_structure = true;
                } else if self.depth == 1 && self.in_root_map {
                    if let Some((key, key_line)) = self.pending_key.take() {
                        self.in_value_seq = true;
                        self.push_empty_entry(key, key_line, true);
                    } else {
                        self.unsupported_structure = true;
                    }
                }
                self.depth += 1;
            }
            YamlEvent::SequenceEnd => {
                self.depth = self.depth.saturating_sub(1);
                if self.depth == 1 && self.in_root_map {
                    self.finish_current();
                }
            }
            YamlEvent::Scalar(value, style, _, _) => {
                if self.depth == 0 {
                    self.unsupported_structure = true;
                } else {
                    self.push_scalar(value, style, marker.line());
                }
            }
            YamlEvent::Alias(_) => {
                self.has_alias = true;
                if self.depth == 0 {
                    self.unsupported_structure = true;
                } else if self.depth == 1 && self.in_root_map {
                    if let Some((key, key_line)) = self.pending_key.take() {
                        self.push_empty_entry(key, key_line, false);
                        self.finish_current();
                    } else {
                        self.unsupported_structure = true;
                    }
                }
            }
            _ => {}
        }
    }
}

impl FrontmatterMetadata {
    pub fn parse(source: &str) -> Self {
        let Some((yaml_start, yaml_end, body_offset, block_range)) = Self::detect_bounds(source)
        else {
            return Self::default();
        };
        let yaml = &source[yaml_start..yaml_end];
        let (entries, yaml_valid) = Self::parse_yaml_entries(yaml);
        let yaml_line_starts = Self::line_starts(yaml, yaml_start);
        let editable = Self::is_block_editable(yaml, &entries, yaml_valid);
        let mut title = String::new();
        let mut aliases = Vec::new();
        let mut properties = Vec::new();
        let mut title_line = None;
        for index in 0..entries.len() {
            let entry = &entries[index];
            let key = entry.key.trim();
            if key.is_empty() {
                continue;
            }
            let (start, end) = if editable {
                let start = yaml_line_starts
                    .get(entry.key_line.saturating_sub(1))
                    .copied()
                    .unwrap_or(yaml_start);
                let end = entries
                    .get(index + 1)
                    .and_then(|next| {
                        yaml_line_starts
                            .get(next.key_line.saturating_sub(1))
                            .copied()
                    })
                    .unwrap_or(yaml_end);
                (start, end)
            } else {
                (yaml_start, yaml_start)
            };
            let kind = Self::infer_kind(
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
            if title.is_empty() && key.eq_ignore_ascii_case("title") {
                title = values.first().cloned().unwrap_or_default();
                title_line = Some(entry.key_line as u32);
            }
            if key.eq_ignore_ascii_case("alias") || key.eq_ignore_ascii_case("aliases") {
                aliases.extend(values.iter().cloned());
            }
            properties.push(FrontmatterProperty {
                key: key.to_string(),
                kind,
                values,
                start,
                end,
            });
        }
        Self {
            title,
            aliases,
            properties,
            title_line,
            body_offset,
            block_range: Some(block_range),
            content_end: Some(yaml_end),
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
        if key.trim().is_empty() {
            return FrontmatterSlot::Span {
                start: content_end,
                end: content_end,
                present: false,
            };
        }
        for property in &self.properties {
            if property.key.eq_ignore_ascii_case(key.trim()) {
                return FrontmatterSlot::Span {
                    start: property.start,
                    end: property.end,
                    present: true,
                };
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
        for pair in entries.windows(2) {
            if pair[0].key_line >= pair[1].key_line {
                return false;
            }
        }
        true
    }

    pub(crate) fn detect_bounds(source: &str) -> Option<(usize, usize, usize, Range<usize>)> {
        let mut events = Parser::new_ext(source, MarkdownParser::base_options()).into_offset_iter();
        let (Event::Start(Tag::MetadataBlock(MetadataBlockKind::YamlStyle)), range) =
            events.next()?
        else {
            return None;
        };
        if range.start != 0 || range.end > source.len() {
            return None;
        }
        let block = &source[range.start..range.end];
        let mut lines = block.split_inclusive('\n');
        let first = lines.next()?;
        if first.trim_end_matches(['\r', '\n']) != "---" {
            return None;
        }
        let yaml_start = first.len();
        let mut offset = yaml_start;
        let mut yaml_end = None;
        let mut closing_end = None;
        let mut closing_had_newline = false;
        for line in lines {
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if trimmed == "---" || trimmed == "..." {
                yaml_end = Some(offset);
                closing_end = Some(offset + line.len());
                closing_had_newline = line.ends_with('\n');
                break;
            }
            offset += line.len();
        }
        let yaml_end = yaml_end?;
        let mut body_offset = closing_end?;
        if !closing_had_newline && body_offset < source.len() {
            let rest = &source[body_offset..];
            if rest.starts_with("\r\n") {
                body_offset += 2;
            } else if rest.starts_with('\n') {
                body_offset += 1;
            }
        }
        Some((yaml_start, yaml_end, body_offset, 0..body_offset))
    }

    fn parse_yaml_entries(yaml: &str) -> (Vec<ParsedEntry>, bool) {
        YamlHashQuoter(yaml).parse_entries()
    }

    fn line_starts(slice: &str, base: usize) -> Vec<usize> {
        let mut starts = vec![base];
        for (index, byte) in slice.bytes().enumerate() {
            if byte == b'\n' {
                starts.push(base + index + 1);
            }
        }
        starts
    }

    fn infer_kind(
        key: &str,
        plain: Option<&str>,
        values: &[String],
        is_list: bool,
    ) -> PropertyKind {
        if key.eq_ignore_ascii_case("tag") || key.eq_ignore_ascii_case("tags") {
            return PropertyKind::Tags;
        }
        if is_list {
            return PropertyKind::List;
        }
        if let Some(raw) = plain {
            let trimmed = raw.trim();
            if matches!(trimmed.to_ascii_lowercase().as_str(), "true" | "false") {
                return PropertyKind::Checkbox;
            }
            if !trimmed.is_empty() && trimmed.parse::<f64>().is_ok() {
                return PropertyKind::Number;
            }
        }
        if values.first().is_some_and(|value| Self::is_iso_date(value)) {
            return PropertyKind::Date;
        }
        if values
            .first()
            .is_some_and(|value| value.starts_with("[[") && value.ends_with("]]"))
        {
            return PropertyKind::Link;
        }
        PropertyKind::Text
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

struct YamlHashQuoter<'a>(&'a str);

impl YamlHashQuoter<'_> {
    fn parse_entries(&self) -> (Vec<ParsedEntry>, bool) {
        let mut collector = YamlCollector::default();
        if YamlParser::new(self.0.chars())
            .load(&mut collector, false)
            .is_ok()
        {
            let editable =
                collector.saw_root_map && !collector.has_alias && !collector.unsupported_structure;
            return (collector.entries, editable);
        }
        let quoted = self.quote();
        if quoted == self.0 {
            return (Vec::new(), false);
        }
        let mut retry = YamlCollector::default();
        if YamlParser::new(quoted.chars())
            .load(&mut retry, false)
            .is_ok()
        {
            let editable = retry.saw_root_map && !retry.has_alias && !retry.unsupported_structure;
            (retry.entries, editable)
        } else {
            (Vec::new(), false)
        }
    }

    fn quote(&self) -> String {
        let yaml = self.0;
        let mut out = String::with_capacity(yaml.len() + 8);
        let bytes = yaml.as_bytes();
        let mut index = 0;
        let mut in_single = false;
        let mut in_double = false;
        let mut bracket_depth = 0usize;
        while index < bytes.len() {
            let byte = bytes[index];
            if in_double && byte == b'\\' && index + 1 < bytes.len() {
                out.push('\\');
                let next = yaml[index + 1..].chars().next().unwrap();
                out.push(next);
                index += 1 + next.len_utf8();
                continue;
            }
            if byte == b'\'' && !in_double {
                in_single = !in_single;
                out.push('\'');
                index += 1;
                continue;
            }
            if byte == b'"' && !in_single {
                in_double = !in_double;
                out.push('"');
                index += 1;
                continue;
            }
            if !in_single && !in_double {
                if byte == b'[' {
                    bracket_depth += 1;
                } else if byte == b']' {
                    bracket_depth = bracket_depth.saturating_sub(1);
                } else if byte == b'#' {
                    let prev_non_space = bytes[..index]
                        .iter()
                        .rev()
                        .find(|&&b| !matches!(b, b' ' | b'\t'))
                        .copied();
                    let is_tag_pos = index > 0
                        && ((bracket_depth > 0
                            && matches!(bytes[index - 1], b'[' | b',' | b' ' | b'\t'))
                            || (matches!(bytes[index - 1], b' ' | b'\t' | b':')
                                && matches!(prev_non_space, Some(b':' | b'-' | b'[' | b','))));
                    if is_tag_pos {
                        let end = index
                            + 1
                            + bytes[index + 1..]
                                .iter()
                                .take_while(|&&b| {
                                    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'/')
                                })
                                .count();
                        if end > index + 1 {
                            out.push('"');
                            out.push_str(&yaml[index..end]);
                            out.push('"');
                            index = end;
                            continue;
                        }
                    } else if index == 0 || matches!(bytes[index - 1], b' ' | b'\t' | b'\n' | b'\r')
                    {
                        let end = bytes[index..]
                            .iter()
                            .position(|&b| b == b'\n')
                            .map_or(bytes.len(), |rel| index + rel + 1);
                        out.push_str(&yaml[index..end]);
                        index = end;
                        continue;
                    }
                }
            }
            let ch = yaml[index..].chars().next().unwrap();
            out.push(ch);
            index += ch.len_utf8();
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_frontmatter_boundaries_title_tags_and_body_offset() {
        let text = "---\ntitle: \"Page title\"\ntags: [#one]\n---\n\nBody\n";
        let metadata = FrontmatterMetadata::parse(text);
        assert_eq!(metadata.title, "Page title");
        assert_eq!(metadata.title_line, Some(1));
        assert_eq!(metadata.properties.len(), 2);
        assert_eq!(metadata.properties[1].kind, PropertyKind::Tags);
        assert_eq!(metadata.properties[1].values, ["one"]);
        assert_eq!(&text[metadata.body_offset..], "\nBody\n");
    }

    #[test]
    fn parses_quoted_titles_and_alias_lists_without_splitting_commas() {
        let text =
            "---\ntitle: \"Research, Notes\"\naliases:\n  - RN\n  - \"Reading Notes\"\n---\n";
        let metadata = FrontmatterMetadata::parse(text);
        assert_eq!(metadata.title, "Research, Notes");
        assert_eq!(metadata.aliases, ["RN", "Reading Notes"]);
    }

    #[test]
    fn inline_list_title_keeps_title_source_line() {
        let metadata =
            FrontmatterMetadata::parse("---\nstatus: draft\ntitle: [Primary, Alias]\n---\n");
        assert_eq!(metadata.title, "Primary");
        assert_eq!(metadata.title_line, Some(2));
    }

    #[test]
    fn ignores_incomplete_or_missing_frontmatter() {
        assert_eq!(
            FrontmatterMetadata::parse("# Title\n"),
            FrontmatterMetadata::default()
        );
        assert_eq!(
            FrontmatterMetadata::parse("---\ntitle: Missing close\n"),
            FrontmatterMetadata::default()
        );
    }

    #[test]
    fn parses_typed_properties_and_malformed_yaml_safely() {
        let metadata = FrontmatterMetadata::parse(
            "---\npublished: true\nrating: 4.5\ndue: 2026-07-25\nrelated: '[[Roadmap]]'\npeople:\n  - Ada\n  - Lin\n---\n",
        );
        let kinds: Vec<_> = metadata
            .properties
            .iter()
            .map(|property| property.kind)
            .collect();
        assert_eq!(
            kinds,
            [
                PropertyKind::Checkbox,
                PropertyKind::Number,
                PropertyKind::Date,
                PropertyKind::Link,
                PropertyKind::List,
            ]
        );
        assert_eq!(metadata.properties[4].values, ["Ada", "Lin"]);

        let broken = "---\ntitle: [unterminated\n---\n\nBody\n";
        let fallback = FrontmatterMetadata::parse(broken);
        assert!(fallback.properties.is_empty());
        assert_eq!(&broken[fallback.body_offset..], "\nBody\n");
        assert_eq!(fallback.property_slot("title"), FrontmatterSlot::Uneditable);

        let flow = "---\n{title: Old, aliases: [Alias]}\n---\n\nBody\n";
        let flow_meta = FrontmatterMetadata::parse(flow);
        assert_eq!(flow_meta.title, "Old");
        assert_eq!(flow_meta.aliases, ["Alias"]);
        assert_eq!(
            flow_meta.property_slot("title"),
            FrontmatterSlot::Uneditable
        );
        assert_eq!(
            flow_meta.property_slot("aliases"),
            FrontmatterSlot::Uneditable
        );
    }

    #[test]
    fn yaml_aliases_keep_subsequent_keys_aligned_and_disable_block_editing() {
        let text = "---\nbase: &b \"hello\"\ntitle: *b\nstatus: draft\n---\n";
        let metadata = FrontmatterMetadata::parse(text);
        assert!(!metadata.editable);
        assert_eq!(
            metadata.property_slot("status"),
            FrontmatterSlot::Uneditable
        );
        let status = metadata
            .properties
            .iter()
            .find(|prop| prop.key == "status")
            .unwrap();
        assert_eq!(status.values, ["draft"]);
    }

    #[test]
    fn escaped_quotes_inside_double_quoted_strings_do_not_break_inline_hash_tag_quoting() {
        let text = "---\ntitle: \"5\\\" screen\"\ntags: [#rust]\n---\n";
        let metadata = FrontmatterMetadata::parse(text);
        assert_eq!(metadata.title, "5\" screen");
        let tags = metadata
            .properties
            .iter()
            .find(|prop| prop.key == "tags")
            .unwrap();
        assert_eq!(tags.values, ["rust"]);
    }
}
