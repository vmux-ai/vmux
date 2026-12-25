use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use vmux_path::BoundedFile;

use crate::Result;
use vmux_dx::fs_jobs::ReadDir;

const MAX_FTL_BYTES: u64 = 16 * 1024 * 1024;
const REFERENCE_LOCALE: &str = "en-US";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct I18nVariableMismatch {
    pub key: String,
    pub expected: Vec<String>,
    pub actual: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct I18nLocaleAudit {
    pub locale: String,
    pub missing_keys: Vec<String>,
    pub extra_keys: Vec<String>,
    pub duplicate_keys: Vec<String>,
    pub variable_mismatches: Vec<I18nVariableMismatch>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct I18nCatalogAudit {
    pub directory: String,
    pub reference_keys: usize,
    pub locales_checked: usize,
    pub reference_duplicates: Vec<String>,
    pub issues: Vec<I18nLocaleAudit>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct I18nAuditReport {
    pub ok: bool,
    pub catalogs: Vec<I18nCatalogAudit>,
    pub diagnostics: Vec<String>,
}

struct ParsedFtl {
    entries: BTreeMap<String, BTreeSet<String>>,
    duplicates: Vec<String>,
}

impl From<&str> for ParsedFtl {
    fn from(source: &str) -> Self {
        let mut raw_bodies: BTreeMap<String, String> = BTreeMap::new();
        let mut duplicates = Vec::new();
        let mut current_key: Option<String> = None;

        for line in source.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let starts_indented = line.starts_with(' ') || line.starts_with('\t');
            if !starts_indented && line.starts_with('#') {
                current_key = None;
                continue;
            }
            if !starts_indented && let Some((raw_id, rest)) = line.split_once('=') {
                let id = raw_id.trim();
                if !id.is_empty() {
                    if raw_bodies.contains_key(id) {
                        duplicates.push(id.to_owned());
                    }
                    raw_bodies.insert(id.to_owned(), rest.to_owned());
                    current_key = Some(id.to_owned());
                    continue;
                }
            }
            if starts_indented
                && let Some(key) = &current_key
                && let Some(body) = raw_bodies.get_mut(key)
            {
                body.push('\n');
                body.push_str(line);
            }
        }

        let mut entries = BTreeMap::new();
        for (key, body) in raw_bodies {
            entries.insert(key, ExtractedVars::from(body.as_str()).0);
        }
        duplicates.sort();
        duplicates.dedup();
        Self {
            entries,
            duplicates,
        }
    }
}

struct ExtractedVars(BTreeSet<String>);

impl From<&str> for ExtractedVars {
    fn from(body: &str) -> Self {
        let mut vars = BTreeSet::new();
        let mut chars = body.chars().peekable();
        let mut brace_depth = 0usize;
        let mut in_string = false;
        let mut escaped = false;

        while let Some(ch) = chars.next() {
            if in_string {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_string = false;
                }
                continue;
            }
            match ch {
                '"' if brace_depth > 0 => in_string = true,
                '{' => brace_depth += 1,
                '}' => brace_depth = brace_depth.saturating_sub(1),
                '$' if brace_depth > 0 => {
                    if let Some(&first) = chars.peek()
                        && first.is_ascii_alphabetic()
                    {
                        let mut ident = String::new();
                        while let Some(&next) = chars.peek() {
                            if next.is_ascii_alphanumeric() || next == '_' || next == '-' {
                                ident.push(next);
                                chars.next();
                            } else {
                                break;
                            }
                        }
                        if !ident.is_empty() {
                            vars.insert(ident);
                        }
                    }
                }
                _ => {}
            }
        }
        Self(vars)
    }
}

struct LocaleDirs(Vec<PathBuf>);

impl From<&Path> for LocaleDirs {
    fn from(root: &Path) -> Self {
        if root.join(format!("{REFERENCE_LOCALE}.ftl")).is_file() {
            return Self(vec![root.to_path_buf()]);
        }
        let mut dirs = Vec::new();
        for rel in ["crates/sdk/vmux_i18n/locales", "website/locales"] {
            let candidate = root.join(rel);
            if candidate.join(format!("{REFERENCE_LOCALE}.ftl")).is_file() {
                dirs.push(candidate);
            }
        }
        if dirs.is_empty() {
            let fallback = root.join("locales");
            if fallback.join(format!("{REFERENCE_LOCALE}.ftl")).is_file() {
                dirs.push(fallback);
            }
        }
        Self(dirs)
    }
}

struct CatalogAuditInput<'a> {
    root: &'a Path,
    dir: &'a Path,
}

impl TryFrom<CatalogAuditInput<'_>> for I18nCatalogAudit {
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn try_from(input: CatalogAuditInput<'_>) -> Result<Self> {
        let reference_path = input.dir.join(format!("{REFERENCE_LOCALE}.ftl"));
        let reference_source =
            BoundedFile::read_following_symlinks_to_string(&reference_path, MAX_FTL_BYTES)?;
        let reference = ParsedFtl::from(reference_source.as_str());

        let ReadDir(entries) = ReadDir::try_from(input.dir.to_path_buf())?;
        let mut locale_files = Vec::new();
        for entry in entries.into_iter().flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("ftl") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            locale_files.push((stem.to_owned(), path));
        }
        locale_files.sort_by(|left, right| left.0.cmp(&right.0));

        let mut issues = Vec::new();
        for (locale, path) in &locale_files {
            if locale == REFERENCE_LOCALE {
                continue;
            }
            let source = BoundedFile::read_following_symlinks_to_string(path, MAX_FTL_BYTES)?;
            let parsed = ParsedFtl::from(source.as_str());
            let mut missing_keys = Vec::new();
            let mut extra_keys = Vec::new();
            let mut variable_mismatches = Vec::new();

            for (key, expected_vars) in &reference.entries {
                match parsed.entries.get(key) {
                    None => missing_keys.push(key.clone()),
                    Some(actual_vars) if actual_vars != expected_vars => {
                        variable_mismatches.push(I18nVariableMismatch {
                            key: key.clone(),
                            expected: expected_vars.iter().cloned().collect(),
                            actual: actual_vars.iter().cloned().collect(),
                        });
                    }
                    Some(_) => {}
                }
            }
            for key in parsed.entries.keys() {
                if !reference.entries.contains_key(key) {
                    extra_keys.push(key.clone());
                }
            }
            if !missing_keys.is_empty()
                || !extra_keys.is_empty()
                || !parsed.duplicates.is_empty()
                || !variable_mismatches.is_empty()
            {
                issues.push(I18nLocaleAudit {
                    locale: locale.clone(),
                    missing_keys,
                    extra_keys,
                    duplicate_keys: parsed.duplicates,
                    variable_mismatches,
                });
            }
        }

        let directory = input
            .dir
            .strip_prefix(input.root)
            .map(|rel| {
                let text = rel.to_string_lossy().replace('\\', "/");
                if text.is_empty() { ".".into() } else { text }
            })
            .unwrap_or_else(|_| input.dir.display().to_string());

        Ok(Self {
            directory,
            reference_keys: reference.entries.len(),
            locales_checked: locale_files.len(),
            reference_duplicates: reference.duplicates,
            issues,
        })
    }
}

impl TryFrom<&Path> for I18nAuditReport {
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn try_from(root: &Path) -> Result<Self> {
        let dirs = LocaleDirs::from(root).0;
        if dirs.is_empty() {
            return Err(format!(
                "No Fluent locale catalog containing {REFERENCE_LOCALE}.ftl found under {}",
                root.display()
            )
            .into());
        }
        let mut catalogs = Vec::with_capacity(dirs.len());
        let mut diagnostics = Vec::new();
        for dir in &dirs {
            let audit = I18nCatalogAudit::try_from(CatalogAuditInput { root, dir })?;
            for dup in &audit.reference_duplicates {
                diagnostics.push(format!(
                    "{}/{REFERENCE_LOCALE}.ftl: duplicate key `{dup}`",
                    audit.directory
                ));
            }
            for issue in &audit.issues {
                for key in &issue.missing_keys {
                    diagnostics.push(format!(
                        "{}/{}.ftl: missing key `{key}`",
                        audit.directory, issue.locale
                    ));
                }
                for key in &issue.extra_keys {
                    diagnostics.push(format!(
                        "{}/{}.ftl: extra key `{key}` not in {REFERENCE_LOCALE}.ftl",
                        audit.directory, issue.locale
                    ));
                }
                for key in &issue.duplicate_keys {
                    diagnostics.push(format!(
                        "{}/{}.ftl: duplicate key `{key}`",
                        audit.directory, issue.locale
                    ));
                }
                for mismatch in &issue.variable_mismatches {
                    diagnostics.push(format!(
                        "{}/{}.ftl: variable mismatch on `{}` (expected {:?}, got {:?})",
                        audit.directory,
                        issue.locale,
                        mismatch.key,
                        mismatch.expected,
                        mismatch.actual
                    ));
                }
            }
            catalogs.push(audit);
        }
        Ok(Self {
            ok: diagnostics.is_empty(),
            catalogs,
            diagnostics,
        })
    }
}
