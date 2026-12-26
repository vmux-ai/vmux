use std::collections::BTreeSet;

use super::spec::{SpecRuleKind, SpecViolation};

const RESOURCE_ANTI_PATTERN_SUFFIXES: &[&str] = &["Registry", "Manager", "Pool", "Store", "Config"];

struct IsTableSeparator(bool);

impl From<&str> for IsTableSeparator {
    fn from(trimmed: &str) -> Self {
        Self(
            trimmed.starts_with('|')
                && trimmed.contains('-')
                && trimmed
                    .bytes()
                    .all(|b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t')),
        )
    }
}

struct HasResourceWord(bool);

impl From<&str> for HasResourceWord {
    fn from(text: &str) -> Self {
        let found = text
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .any(|word| word == "Resource");
        Self(found)
    }
}

struct HasConcreteTypeName(bool);

impl From<&str> for HasConcreteTypeName {
    fn from(text: &str) -> Self {
        let found = text
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .any(|word| {
                let mut chars = word.chars();
                chars.next().is_some_and(|c| c.is_ascii_uppercase())
                    && chars.any(|c| c.is_ascii_lowercase())
                    && !matches!(
                        word,
                        "Resource"
                            | "Global"
                            | "Shared"
                            | "Singleton"
                            | "Process"
                            | "Runtime"
                            | "Host"
                            | "App"
                            | "World"
                            | "Entity"
                    )
            });
        Self(found)
    }
}

struct BadResourceIdents(Vec<String>);

impl From<&str> for BadResourceIdents {
    fn from(text: &str) -> Self {
        let bytes = text.as_bytes();
        let mut found = Vec::new();
        let mut pos = 0;
        while pos < bytes.len() {
            if !bytes[pos].is_ascii_uppercase() {
                pos += 1;
                continue;
            }
            let start = pos;
            while pos < bytes.len() && (bytes[pos].is_ascii_alphanumeric() || bytes[pos] == b'_') {
                pos += 1;
            }
            let prev = start.checked_sub(1).and_then(|i| bytes.get(i)).copied();
            if prev.is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'*')) {
                continue;
            }
            let backticked = prev == Some(b'`') && bytes.get(pos) == Some(&b'`');
            let Some(ident) = text.get(start..pos) else {
                continue;
            };
            let matches_suffix = RESOURCE_ANTI_PATTERN_SUFFIXES.iter().any(|suffix| {
                ident.ends_with(suffix) && (ident.len() > suffix.len() || backticked)
            });
            if matches_suffix && !found.iter().any(|existing| existing == ident) {
                found.push(ident.to_owned());
            }
        }
        Self(found)
    }
}

pub(super) struct ResourceAntiPatternAudit(pub(super) Vec<SpecViolation>);

impl From<&[(usize, String)]> for ResourceAntiPatternAudit {
    fn from(lines: &[(usize, String)]) -> Self {
        let mut violations = Vec::new();
        for (idx, (line_no, line)) in lines.iter().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() || IsTableSeparator::from(trimmed).0 {
                continue;
            }
            let mut flagged = BTreeSet::new();
            if trimmed.starts_with('|') {
                if lines
                    .get(idx + 1)
                    .is_some_and(|(_, next)| IsTableSeparator::from(next.trim()).0)
                {
                    continue;
                }
                let cells: Vec<&str> = trimmed.trim_matches('|').split('|').collect();
                for (cell_idx, &cell) in cells.iter().enumerate() {
                    if !HasResourceWord::from(cell).0 {
                        continue;
                    }
                    flagged.extend(BadResourceIdents::from(cell).0);
                    if !HasConcreteTypeName::from(cell).0 {
                        let neighbor = if cell_idx == 0 {
                            cells.get(1)
                        } else {
                            cells.get(cell_idx - 1)
                        };
                        if let Some(&adjacent) = neighbor {
                            flagged.extend(BadResourceIdents::from(adjacent).0);
                        }
                    }
                }
            } else if HasResourceWord::from(trimmed).0 {
                flagged.extend(BadResourceIdents::from(trimmed).0);
            }
            for ident in flagged {
                violations.push(SpecViolation {
                    rule: SpecRuleKind::ResourceAntiPattern,
                    line: Some(*line_no),
                    message: format!(
                        "line {line_no}: Section 3 (ECS Schema) declares Resource anti-pattern `{ident}`; model multi-instance or lifecycle state as Entities + Components instead of a *Registry/*Manager/*Pool/*Store/*Config Resource"
                    ),
                });
            }
        }
        Self(violations)
    }
}
