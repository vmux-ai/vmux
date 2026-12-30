use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

use super::links::MergeSectionFn;
use super::{AgentConfigPaths, ReadConfigFn, WriteConfigFn};

pub(super) type SyncCodexConfigFn = Box<dyn FnOnce(&Path, &[PathBuf], usize) -> io::Result<()>>;

impl From<&AgentConfigPaths> for SyncCodexConfigFn {
    fn from(_: &AgentConfigPaths) -> Self {
        Box::new(|path, skills, memories_bytes| {
            let empty_paths = AgentConfigPaths::default();
            let existing = ReadConfigFn::from(&empty_paths)(path)?;
            let minimum = AgentConfigPaths::MIN_CODEX_PROJECT_DOC_BYTES
                .max(memories_bytes.saturating_add(AgentConfigPaths::CODEX_PROJECT_DOC_HEADROOM));
            let with_limit =
                String::from(RootIntUpdate(&existing, "project_doc_max_bytes", minimum));
            let block = skills
                .iter()
                .map(|skill| {
                    format!(
                        "[[skills.config]]\npath = {}\nenabled = true",
                        serde_json::to_string(skill.to_string_lossy().as_ref())
                            .unwrap_or_else(|_| "\"\"".to_string())
                    )
                })
                .collect::<Vec<_>>()
                .join("\n\n");
            let updated = MergeSectionFn::from(&empty_paths)(
                &with_limit,
                &block,
                AgentConfigPaths::CODEX_SKILLS_START,
                AgentConfigPaths::CODEX_SKILLS_END,
            )?;
            toml::from_str::<toml::Table>(&updated)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            WriteConfigFn::from(&empty_paths)(path, &existing, &updated)
        })
    }
}

pub(super) type SyncVibeConfigFn = Box<dyn FnOnce(&Path, &Path) -> io::Result<usize>>;

impl From<&AgentConfigPaths> for SyncVibeConfigFn {
    fn from(_: &AgentConfigPaths) -> Self {
        Box::new(|path, skills_root| {
            let empty_paths = AgentConfigPaths::default();
            let existing = ReadConfigFn::from(&empty_paths)(path)?;
            let mut values = if existing.is_empty() {
                Vec::new()
            } else {
                let parsed = toml::from_str::<toml::Table>(&existing)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                match parsed.get("skill_paths") {
                    Some(value) => value
                        .as_array()
                        .ok_or_else(|| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                "skill_paths must be an array",
                            )
                        })?
                        .iter()
                        .map(|value| {
                            value.as_str().map(str::to_string).ok_or_else(|| {
                                io::Error::new(
                                    io::ErrorKind::InvalidData,
                                    "skill_paths entries must be strings",
                                )
                            })
                        })
                        .collect::<io::Result<Vec<_>>>()?,
                    None => Vec::new(),
                }
            };
            let knowledge = skills_root.to_string_lossy().into_owned();
            if !values.contains(&knowledge) {
                values.push(knowledge);
            }
            let rendered = format!(
                "[{}]",
                values
                    .iter()
                    .map(|value| {
                        serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_string())
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            let updated = String::from(RootArrayUpdate(&existing, "skill_paths", &rendered));
            toml::from_str::<toml::Table>(&updated)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            WriteConfigFn::from(&empty_paths)(path, &existing, &updated)?;
            Ok(values.len())
        })
    }
}

struct RootIntUpdate<'a>(&'a str, &'a str, usize);

impl From<RootIntUpdate<'_>> for String {
    fn from(RootIntUpdate(existing, key, minimum): RootIntUpdate<'_>) -> Self {
        if let Some(range) = Option::<Range<usize>>::from(RootAssignment {
            doc: existing,
            key,
            array: false,
        }) {
            let line = existing.get(range.clone()).unwrap_or_default();
            let raw = line
                .split_once('=')
                .map(|(_, value)| value)
                .unwrap_or_default()
                .split('#')
                .next()
                .unwrap_or_default()
                .trim();
            let cleaned: Self = raw.chars().filter(|ch| *ch != '_').collect();
            let value = if !raw.starts_with('_') && !raw.ends_with('_') && !raw.contains("__") {
                cleaned.parse::<usize>().unwrap_or_default()
            } else {
                0
            };
            if value >= minimum {
                return existing.to_string();
            }
            return format!(
                "{}{} = {}{}",
                existing.get(..range.start).unwrap_or_default(),
                key,
                minimum,
                existing.get(range.end..).unwrap_or_default()
            );
        }
        if existing.is_empty() {
            format!("{key} = {minimum}\n")
        } else {
            format!("{key} = {minimum}\n\n{existing}")
        }
    }
}

struct RootArrayUpdate<'a>(&'a str, &'a str, &'a str);

impl From<RootArrayUpdate<'_>> for String {
    fn from(RootArrayUpdate(existing, key, rendered): RootArrayUpdate<'_>) -> Self {
        if let Some(range) = Option::<Range<usize>>::from(RootAssignment {
            doc: existing,
            key,
            array: true,
        }) {
            return format!(
                "{}{} = {}{}",
                existing.get(..range.start).unwrap_or_default(),
                key,
                rendered,
                existing.get(range.end..).unwrap_or_default()
            );
        }
        if existing.is_empty() {
            format!("{key} = {rendered}\n")
        } else {
            format!("{key} = {rendered}\n\n{existing}")
        }
    }
}

struct RootAssignment<'a> {
    doc: &'a str,
    key: &'a str,
    array: bool,
}

impl From<RootAssignment<'_>> for Option<Range<usize>> {
    fn from(input: RootAssignment<'_>) -> Self {
        let mut offset = 0;
        let mut multiline = None::<&str>;
        let mut bracket_depth = 0usize;
        for line in input.doc.split_inclusive('\n') {
            if let Some(delim) = multiline {
                if line.match_indices(delim).count() % 2 == 1 {
                    multiline = None;
                }
                offset += line.len();
                continue;
            }
            let trimmed = line.trim_start();
            if bracket_depth == 0 && trimmed.starts_with('[') {
                return None;
            }
            if bracket_depth == 0
                && let Some(value_offset) = Option::<usize>::from(AssignmentOffset {
                    line: trimmed,
                    key: input.key,
                })
            {
                let start = offset + line.len() - trimmed.len();
                if !input.array {
                    let end = offset + line.trim_end_matches('\n').len();
                    return Some(start..end);
                }
                let value_start = start + value_offset;
                let suffix = input.doc.get(value_start..)?;
                let span_end = Option::<usize>::from(ArraySpan(suffix))?;
                return Some(start..value_start + span_end);
            }
            let code = <&str>::from(CodeLine(trimmed));
            multiline = ["\"\"\"", "'''"]
                .into_iter()
                .find(|delim| code.match_indices(delim).count() % 2 == 1);
            bracket_depth = usize::from(BracketAdvance {
                code,
                depth: bracket_depth,
            });
            offset += line.len();
        }
        None
    }
}

struct CodeLine<'a>(&'a str);

impl<'a> From<CodeLine<'a>> for &'a str {
    fn from(line: CodeLine<'a>) -> Self {
        let (mut quoted, mut escaped) = (None::<char>, false);
        for (index, ch) in line.0.char_indices() {
            if let Some(q) = quoted {
                if escaped {
                    escaped = false;
                } else if q == '"' && ch == '\\' {
                    escaped = true;
                } else if ch == q {
                    quoted = None;
                }
            } else if ch == '#' {
                return line.0.get(..index).unwrap_or(line.0);
            } else if ch == '"' || ch == '\'' {
                quoted = Some(ch);
            }
        }
        line.0
    }
}

struct BracketAdvance<'a> {
    code: &'a str,
    depth: usize,
}

impl From<BracketAdvance<'_>> for usize {
    fn from(mut input: BracketAdvance<'_>) -> Self {
        let (mut quoted, mut escaped) = (None::<char>, false);
        for ch in input.code.chars() {
            if let Some(q) = quoted {
                if escaped {
                    escaped = false;
                } else if q == '"' && ch == '\\' {
                    escaped = true;
                } else if ch == q {
                    quoted = None;
                }
            } else if ch == '"' || ch == '\'' {
                quoted = Some(ch);
            } else if ch == '[' {
                input.depth = input.depth.saturating_add(1);
            } else if ch == ']' {
                input.depth = input.depth.saturating_sub(1);
            }
        }
        input.depth
    }
}

pub(super) struct AssignmentOffset<'a> {
    pub(super) line: &'a str,
    pub(super) key: &'a str,
}

impl From<AssignmentOffset<'_>> for Option<usize> {
    fn from(input: AssignmentOffset<'_>) -> Self {
        let (prefix_len, rest) = if let Some(rest) = input.line.strip_prefix(input.key) {
            (input.key.len(), rest)
        } else if let Some(rest) = input
            .line
            .strip_prefix('"')
            .and_then(|s| s.strip_prefix(input.key))
            .and_then(|s| s.strip_prefix('"'))
        {
            (input.key.len() + 2, rest)
        } else {
            let rest = input
                .line
                .strip_prefix('\'')
                .and_then(|s| s.strip_prefix(input.key))
                .and_then(|s| s.strip_prefix('\''))?;
            (input.key.len() + 2, rest)
        };
        let trimmed = rest.trim_start();
        if !trimmed.starts_with('=') {
            return None;
        }
        let equals = rest.len() - trimmed.len();
        Some(prefix_len + equals + 1)
    }
}

struct ArraySpan<'a>(&'a str);

impl From<ArraySpan<'_>> for Option<usize> {
    fn from(input: ArraySpan<'_>) -> Self {
        let bytes = input.0.as_bytes();
        let mut array_start = 0;
        while array_start < bytes.len() {
            match bytes[array_start] {
                b' ' | b'\t' | b'\r' | b'\n' => array_start += 1,
                b'[' => break,
                _ => return None,
            }
        }
        let slice = input.0.get(array_start..)?;
        if !slice.starts_with('[') {
            return None;
        }
        let (mut depth, mut quoted, mut escaped, mut comment) = (0usize, None, false, false);
        for (index, ch) in slice.char_indices() {
            if comment {
                comment = ch != '\n';
            } else if let Some(q) = quoted {
                (escaped, quoted) = match (escaped, q == '"' && ch == '\\', ch == q) {
                    (true, _, _) => (false, Some(q)),
                    (_, true, _) => (true, Some(q)),
                    (_, _, true) => (false, None),
                    _ => (false, Some(q)),
                };
            } else if ch == '#' {
                comment = true;
            } else if ch == '"' || ch == '\'' {
                quoted = Some(ch);
            } else if ch == '[' {
                depth += 1;
            } else if ch == ']' {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(array_start + index + 1);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod toml_scanner_tests {
    use super::{RootArrayUpdate, RootIntUpdate};

    #[test]
    fn finds_root_keys_after_triple_quote_comments_and_nested_arrays() {
        let doc = "# example \"\"\"\nmatrix = [\n  [\"a\", \"b\"],\n]\n\"skill_paths\" = [\"/old\"]\nproject_doc_max_bytes = 100\n";
        let updated_array =
            String::from(RootArrayUpdate(doc, "skill_paths", "[\"/old\", \"/new\"]"));
        let parsed_array: toml::Table = toml::from_str(&updated_array).expect("valid toml");
        assert_eq!(parsed_array["skill_paths"].as_array().unwrap().len(), 2);

        let updated_int = String::from(RootIntUpdate(doc, "project_doc_max_bytes", 500));
        let parsed_int: toml::Table = toml::from_str(&updated_int).expect("valid toml");
        assert_eq!(parsed_int["project_doc_max_bytes"].as_integer(), Some(500));
    }
}
