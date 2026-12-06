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
        let with_limit = Self::ensure_root_integer(&existing, "project_doc_max_bytes", minimum);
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
        Self::write_changed(path, &existing, &updated)
    }

    fn ensure_root_integer(existing: &str, key: &str, minimum: usize) -> String {
        if let Some(range) = Self::root_assignment_line(existing, key) {
            let line = &existing[range.clone()];
            let value = line
                .split_once('=')
                .map(|(_, value)| value)
                .unwrap_or_default()
                .split('#')
                .next()
                .unwrap_or_default()
                .trim()
                .parse::<usize>()
                .unwrap_or_default();
            if value >= minimum {
                return existing.to_string();
            }
            return format!(
                "{}{} = {}{}",
                &existing[..range.start],
                key,
                minimum,
                &existing[range.end..]
            );
        }
        if existing.is_empty() {
            format!("{key} = {minimum}\n")
        } else {
            format!("{key} = {minimum}\n\n{existing}")
        }
    }

    pub(super) fn sync_vibe_config(path: &Path, skills_root: &Path) -> io::Result<()> {
        let existing = Self::read_optional(path)?;
        let mut values = if existing.is_empty() {
            Vec::new()
        } else {
            let parsed = existing
                .parse::<toml::Value>()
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
        let updated = Self::replace_root_array(&existing, "skill_paths", &rendered);
        Self::write_changed(path, &existing, &updated)
    }

    fn replace_root_array(existing: &str, key: &str, rendered: &str) -> String {
        if let Some(range) = Self::root_array_assignment(existing, key) {
            return format!(
                "{}{} = {}{}",
                &existing[..range.start],
                key,
                rendered,
                &existing[range.end..]
            );
        }
        if existing.is_empty() {
            format!("{key} = {rendered}\n")
        } else {
            format!("{key} = {rendered}\n\n{existing}")
        }
    }

    fn root_assignment_line(text: &str, key: &str) -> Option<Range<usize>> {
        let mut offset = 0;
        for line in text.split_inclusive('\n') {
            let trimmed = line.trim_start();
            if trimmed.starts_with('[') {
                return None;
            }
            if Self::assignment_value_offset(trimmed, key).is_some() {
                let indentation = line.len() - trimmed.len();
                let end = offset + line.trim_end_matches('\n').len();
                return Some(offset + indentation..end);
            }
            offset += line.len();
        }
        None
    }

    fn root_array_assignment(text: &str, key: &str) -> Option<Range<usize>> {
        let mut offset = 0;
        for line in text.split_inclusive('\n') {
            let trimmed = line.trim_start();
            if trimmed.starts_with('[') {
                return None;
            }
            if let Some(value_offset) = Self::assignment_value_offset(trimmed, key) {
                let start = offset + line.len() - trimmed.len();
                let value_start = start + value_offset;
                let suffix = &text[value_start..];
                let array_start = suffix.find('[')?;
                let array_end = Self::array_end(&suffix[array_start..])?;
                return Some(start..value_start + array_start + array_end);
            }
            offset += line.len();
        }
        None
    }

    pub(super) fn assignment_value_offset(line: &str, key: &str) -> Option<usize> {
        let rest = line.strip_prefix(key)?;
        let trimmed = rest.trim_start();
        if !trimmed.starts_with('=') {
            return None;
        }
        let equals = rest.len() - trimmed.len();
        Some(key.len() + equals + 1)
    }

    fn array_end(text: &str) -> Option<usize> {
        let mut depth = 0usize;
        let mut quoted = None;
        let mut escaped = false;
        let mut in_comment = false;
        for (index, character) in text.char_indices() {
            if in_comment {
                if character == '\n' {
                    in_comment = false;
                }
                continue;
            }
            if let Some(quote) = quoted {
                if escaped {
                    escaped = false;
                } else if quote == '"' && character == '\\' {
                    escaped = true;
                } else if character == quote {
                    quoted = None;
                }
                continue;
            }
            match character {
                '#' => in_comment = true,
                '"' | '\'' => quoted = Some(character),
                '[' => depth += 1,
                ']' => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(index + character.len_utf8());
                    }
                }
                _ => {}
            }
        }
        None
    }
}
