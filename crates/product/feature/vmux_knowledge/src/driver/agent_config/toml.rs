use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

use super::AgentConfigPaths;

impl AgentConfigPaths {
    pub(super) fn sync_codex_config(
        path: &Path,
        skills: &[PathBuf],
        memories_bytes: usize,
    ) -> io::Result<()> {
        let existing = Self::read_optional(path)?;
        let minimum = Self::MIN_CODEX_PROJECT_DOC_BYTES
            .max(memories_bytes.saturating_add(Self::CODEX_PROJECT_DOC_HEADROOM));
        let with_limit =
            TomlDocument(&existing).ensure_root_integer("project_doc_max_bytes", minimum);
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
        let updated = Self::merge_managed_section(
            &with_limit,
            &block,
            Self::CODEX_SKILLS_START,
            Self::CODEX_SKILLS_END,
        )?;
        toml::from_str::<toml::Table>(&updated)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        Self::write_changed(path, &existing, &updated)
    }

    pub(super) fn sync_vibe_config(path: &Path, skills_root: &Path) -> io::Result<()> {
        let existing = Self::read_optional(path)?;
        let mut values = if existing.is_empty() {
            Vec::new()
        } else {
            let parsed = toml::from_str::<toml::Table>(&existing)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            match parsed.get("skill_paths") {
                Some(value) => value
                    .as_array()
                    .ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidData, "skill_paths must be an array")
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
                .map(|value| serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_string()))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let updated = TomlDocument(&existing).replace_root_array("skill_paths", &rendered);
        toml::from_str::<toml::Table>(&updated)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        Self::write_changed(path, &existing, &updated)
    }

    #[cfg(test)]
    pub(super) fn assignment_value_offset(line: &str, key: &str) -> Option<usize> {
        TomlDocument(line).assignment_value_offset(key)
    }
}

struct TomlDocument<'a>(&'a str);

impl<'a> TomlDocument<'a> {
    fn ensure_root_integer(&self, key: &str, minimum: usize) -> String {
        let existing = self.0;
        if let Some(range) = self.root_assignment_line(key) {
            let line = existing.get(range.clone()).unwrap_or_default();
            let raw = line
                .split_once('=')
                .map(|(_, value)| value)
                .unwrap_or_default()
                .split('#')
                .next()
                .unwrap_or_default()
                .trim();
            let cleaned: String = raw.chars().filter(|ch| *ch != '_').collect();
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

    fn replace_root_array(&self, key: &str, rendered: &str) -> String {
        let existing = self.0;
        if let Some(range) = self.root_array_assignment(key) {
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

    fn root_assignment_line(&self, key: &str) -> Option<Range<usize>> {
        let mut offset = 0;
        let mut multiline = None::<&str>;
        let mut bracket_depth = 0usize;
        for line in self.0.split_inclusive('\n') {
            if let Some(delim) = multiline {
                if Self::toggles_multiline(line, delim) {
                    multiline = None;
                }
                offset += line.len();
                continue;
            }
            let trimmed = line.trim_start();
            if bracket_depth == 0 && trimmed.starts_with('[') {
                return None;
            }
            if bracket_depth == 0 && TomlDocument(trimmed).assignment_value_offset(key).is_some() {
                let indentation = line.len() - trimmed.len();
                let end = offset + line.trim_end_matches('\n').len();
                return Some(offset + indentation..end);
            }
            let code = TomlDocument(trimmed).strip_comment();
            multiline = Self::opened_multiline(code);
            bracket_depth = TomlDocument(code).next_bracket_depth(bracket_depth);
            offset += line.len();
        }
        None
    }

    fn root_array_assignment(&self, key: &str) -> Option<Range<usize>> {
        let mut offset = 0;
        let mut multiline = None::<&str>;
        let mut bracket_depth = 0usize;
        for line in self.0.split_inclusive('\n') {
            if let Some(delim) = multiline {
                if Self::toggles_multiline(line, delim) {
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
                && let Some(value_offset) = TomlDocument(trimmed).assignment_value_offset(key)
            {
                let start = offset + line.len() - trimmed.len();
                let value_start = start + value_offset;
                let suffix = self.0.get(value_start..)?;
                let array_start = TomlDocument(suffix).value_array_start()?;
                let array_end = TomlDocument(suffix.get(array_start..)?).array_end()?;
                return Some(start..value_start + array_start + array_end);
            }
            let code = TomlDocument(trimmed).strip_comment();
            multiline = Self::opened_multiline(code);
            bracket_depth = TomlDocument(code).next_bracket_depth(bracket_depth);
            offset += line.len();
        }
        None
    }

    fn value_array_start(&self) -> Option<usize> {
        let bytes = self.0.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b' ' | b'\t' | b'\r' | b'\n' => i += 1,
                b'[' => return Some(i),
                _ => return None,
            }
        }
        None
    }

    fn strip_comment(&self) -> &'a str {
        let (mut quoted, mut escaped) = (None::<char>, false);
        for (index, ch) in self.0.char_indices() {
            if let Some(q) = quoted {
                if escaped {
                    escaped = false;
                } else if q == '"' && ch == '\\' {
                    escaped = true;
                } else if ch == q {
                    quoted = None;
                }
            } else if ch == '#' {
                return self.0.get(..index).unwrap_or(self.0);
            } else if ch == '"' || ch == '\'' {
                quoted = Some(ch);
            }
        }
        self.0
    }

    fn next_bracket_depth(&self, mut depth: usize) -> usize {
        let (mut quoted, mut escaped) = (None::<char>, false);
        for ch in self.0.chars() {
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
                depth = depth.saturating_add(1);
            } else if ch == ']' {
                depth = depth.saturating_sub(1);
            }
        }
        depth
    }

    fn opened_multiline(line: &str) -> Option<&'static str> {
        ["\"\"\"", "'''"]
            .into_iter()
            .find(|delim| Self::toggles_multiline(line, delim))
    }

    fn toggles_multiline(line: &str, delim: &str) -> bool {
        line.match_indices(delim).count() % 2 == 1
    }

    fn assignment_value_offset(&self, key: &str) -> Option<usize> {
        let (prefix_len, rest) = if let Some(rest) = self.0.strip_prefix(key) {
            (key.len(), rest)
        } else if let Some(rest) = self
            .0
            .strip_prefix('"')
            .and_then(|s| s.strip_prefix(key))
            .and_then(|s| s.strip_prefix('"'))
        {
            (key.len() + 2, rest)
        } else {
            let rest = self
                .0
                .strip_prefix('\'')
                .and_then(|s| s.strip_prefix(key))
                .and_then(|s| s.strip_prefix('\''))?;
            (key.len() + 2, rest)
        };
        let trimmed = rest.trim_start();
        if !trimmed.starts_with('=') {
            return None;
        }
        let equals = rest.len() - trimmed.len();
        Some(prefix_len + equals + 1)
    }

    fn array_end(&self) -> Option<usize> {
        let (mut depth, mut quoted, mut escaped, mut comment) = (0usize, None, false, false);
        for (index, ch) in self.0.char_indices() {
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
                    return Some(index + 1);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod toml_scanner_tests {
    use super::TomlDocument;

    #[test]
    fn finds_root_keys_after_triple_quote_comments_and_nested_arrays() {
        let doc = "# example \"\"\"\nmatrix = [\n  [\"a\", \"b\"],\n]\n\"skill_paths\" = [\"/old\"]\nproject_doc_max_bytes = 100\n";
        let updated_array =
            TomlDocument(doc).replace_root_array("skill_paths", "[\"/old\", \"/new\"]");
        let parsed_array: toml::Table = toml::from_str(&updated_array).expect("valid toml");
        assert_eq!(parsed_array["skill_paths"].as_array().unwrap().len(), 2);

        let updated_int = TomlDocument(doc).ensure_root_integer("project_doc_max_bytes", 500);
        let parsed_int: toml::Table = toml::from_str(&updated_int).expect("valid toml");
        assert_eq!(parsed_int["project_doc_max_bytes"].as_integer(), Some(500));
    }
}
