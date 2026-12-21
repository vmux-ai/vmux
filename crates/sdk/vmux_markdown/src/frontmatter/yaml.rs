use yaml_rust2::parser::{Event as YamlEvent, MarkedEventReceiver, Parser as YamlParser};
use yaml_rust2::scanner::{Marker, TScalarStyle};

pub(super) struct ParsedEntry {
    pub(super) key: String,
    pub(super) key_line: usize,
    pub(super) is_list: bool,
    pub(super) plain_scalar: Option<String>,
    pub(super) values: Vec<String>,
}

#[derive(Default)]
pub(super) struct YamlCollector {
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
    pub(super) fn parse_entries(yaml: &str) -> (Vec<ParsedEntry>, bool) {
        let mut collector = Self::default();
        if YamlParser::new(yaml.chars())
            .load(&mut collector, false)
            .is_ok()
        {
            let editable =
                collector.saw_root_map && !collector.has_alias && !collector.unsupported_structure;
            return (collector.entries, editable);
        }
        let quoted = YamlHashQuoter(yaml).quote();
        if quoted == yaml {
            return (Vec::new(), false);
        }
        let mut retry = Self::default();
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
                } else {
                    self.unsupported_structure = true;
                    if self.depth == 1
                        && self.in_root_map
                        && let Some((key, key_line)) = self.pending_key.take()
                    {
                        self.push_empty_entry(key, key_line, false);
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
                if self.depth == 0 || self.depth >= 2 {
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

struct YamlHashQuoter<'a>(&'a str);

impl YamlHashQuoter<'_> {
    fn quote(&self) -> String {
        let yaml = self.0;
        let mut out = String::with_capacity(yaml.len() + 8);
        let bytes = yaml.as_bytes();
        let mut index = 0;
        let mut in_single = false;
        let mut in_double = false;
        let mut bracket_depth = 0usize;
        while let Some(rest) = yaml.get(index..)
            && !rest.is_empty()
        {
            let byte = bytes[index];
            if in_double
                && byte == b'\\'
                && let Some(next) = rest.chars().nth(1)
            {
                out.push('\\');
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
                            out.push_str(yaml.get(index..end).unwrap_or(""));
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
                        out.push_str(yaml.get(index..end).unwrap_or(""));
                        index = end;
                        continue;
                    }
                }
            }
            let Some(ch) = rest.chars().next() else { break };
            out.push(ch);
            index += ch.len_utf8();
        }
        out
    }
}
