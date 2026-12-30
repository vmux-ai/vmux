use std::collections::BTreeSet;
use std::error::Error;
use std::path::Path;

use serde_json::{Map, Value};
use vmux_path::BoundedFile;

use crate::Result;
use crate::fs_jobs::ReadDir;
use crate::ts_codegen::{TsContractKind, TsContractSpec};
use crate::ts_codegen_types::{MappedRustType, RustEnumParser, WireId};

type ParsedStruct = (String, usize, Vec<(String, String)>);

const ATTR_PREFIXES: &[(&str, TsContractKind)] = &[
    ("#[vmux_api::ui_state", TsContractKind::UiState),
    ("#[ui_state", TsContractKind::UiState),
    ("#[vmux_api::ui_event", TsContractKind::UiEvent),
    ("#[ui_event", TsContractKind::UiEvent),
    ("#[vmux_api::contract", TsContractKind::Contract),
    ("#[contract", TsContractKind::Contract),
];

pub(crate) struct RustContractScanner<'a>(pub(crate) &'a Path);

impl TryFrom<RustContractScanner<'_>> for Vec<TsContractSpec> {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(scanner: RustContractScanner<'_>) -> Result<Self> {
        if !scanner.0.exists() {
            return Err(
                format!("Rust contract path does not exist: {}", scanner.0.display()).into(),
            );
        }
        let mut files = Vec::new();
        if scanner.0.is_file() {
            files.push(scanner.0.to_path_buf());
        } else {
            let mut stack = vec![scanner.0.to_path_buf()];
            while let Some(dir) = stack.pop() {
                let Ok(ReadDir(entries)) = ReadDir::try_from(dir) else {
                    continue;
                };
                for entry in entries.into_iter().flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        if path.file_name().and_then(|n| n.to_str()) != Some("target") {
                            stack.push(path);
                        }
                    } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
                        files.push(path);
                    }
                }
            }
        }
        files.sort();
        let mut sources = Vec::new();
        for file in files {
            sources.push(BoundedFile::read_following_symlinks_to_string(
                &file,
                16 * 1024 * 1024,
            )?);
        }
        Ok(ParsedContracts::from(sources.as_slice()).0)
    }
}

#[cfg(test)]
impl RustContractScanner<'_> {
    pub(crate) fn parse_source(source: &str) -> Vec<TsContractSpec> {
        ParsedContracts::from([source.to_string()].as_slice()).0
    }
}

struct ParsedContracts(Vec<TsContractSpec>);

impl From<&[String]> for ParsedContracts {
    fn from(sources: &[String]) -> Self {
        let mut known_types = BTreeSet::new();
        for source in sources {
            known_types.extend(SourceTypeNames::from(source.as_str()).0);
        }
        let mut specs = Vec::new();
        for source in sources {
            specs.extend(SourceContractSpecs::from((source.as_str(), &known_types)).0);
        }
        Self(specs)
    }
}

struct DetectedContractKind(Option<TsContractKind>);

impl From<&str> for DetectedContractKind {
    fn from(trimmed: &str) -> Self {
        for &(prefix, kind) in ATTR_PREFIXES {
            if trimmed.strip_prefix(prefix).is_some_and(|rest| {
                rest.is_empty()
                    || matches!(rest.as_bytes().first(), Some(b'(' | b']' | b' ' | b'\t'))
            }) {
                return Self(Some(kind));
            }
        }
        Self(None)
    }
}

struct ConsumedAttr {
    text: String,
    next_idx: usize,
}

impl From<(&[&str], usize)> for ConsumedAttr {
    fn from((lines, start): (&[&str], usize)) -> Self {
        let (mut depth, mut combined, mut idx) = (0i32, String::new(), start);
        while idx < lines.len() {
            let trimmed = lines[idx].trim();
            if !combined.is_empty() {
                combined.push(' ');
            }
            combined.push_str(trimmed);
            for ch in trimmed.chars() {
                depth += i32::from(ch == '[') - i32::from(ch == ']');
            }
            if depth <= 0 {
                return Self {
                    text: combined,
                    next_idx: idx + 1,
                };
            }
            idx += 1;
        }
        Self {
            text: combined,
            next_idx: lines.len(),
        }
    }
}

struct SourceTypeNames(BTreeSet<String>);

impl From<&str> for SourceTypeNames {
    fn from(source: &str) -> Self {
        let mut known = BTreeSet::new();
        let prod = source.split("#[cfg(test)]").next().unwrap_or(source);
        let lines: Vec<&str> = prod.lines().collect();
        let (mut pending, mut idx) = (false, 0usize);
        while idx < lines.len() {
            let trimmed = lines[idx].trim();
            if trimmed.starts_with("#[") {
                pending |= DetectedContractKind::from(trimmed).0.is_some();
                idx = ConsumedAttr::from((lines.as_slice(), idx)).next_idx;
                continue;
            }
            if pending && !trimmed.is_empty() {
                pending = false;
                if let Some((_, after)) = trimmed
                    .split_once("struct ")
                    .or_else(|| trimmed.split_once("enum "))
                {
                    let name: String = after
                        .chars()
                        .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                        .collect();
                    if !name.is_empty() {
                        known.insert(name);
                    }
                }
            }
            idx += 1;
        }
        Self(known)
    }
}

struct SourceContractSpecs(Vec<TsContractSpec>);

impl From<(&str, &BTreeSet<String>)> for SourceContractSpecs {
    fn from((source, known_types): (&str, &BTreeSet<String>)) -> Self {
        let mut specs = Vec::new();
        let prod = source.split("#[cfg(test)]").next().unwrap_or(source);
        let lines: Vec<&str> = prod.lines().collect();
        let (mut pending, mut idx): (Option<(TsContractKind, u16)>, usize) = (None, 0);
        while idx < lines.len() {
            let trimmed = lines[idx].trim();
            if trimmed.starts_with("#[") {
                let consumed = ConsumedAttr::from((lines.as_slice(), idx));
                if let Some(kind) = DetectedContractKind::from(trimmed).0 {
                    let version = consumed
                        .text
                        .split_once("version")
                        .and_then(|(_, after)| after.trim_start().strip_prefix('='))
                        .and_then(|after_eq| {
                            after_eq
                                .trim_start()
                                .chars()
                                .take_while(char::is_ascii_digit)
                                .collect::<String>()
                                .parse::<u16>()
                                .ok()
                        })
                        .unwrap_or(1);
                    pending = Some((kind, version));
                }
                idx = consumed.next_idx;
                continue;
            }
            if let Some((kind, version)) = pending
                && !trimmed.is_empty()
            {
                pending = None;
                if trimmed.contains("enum ")
                    && let Some((spec, end_idx)) =
                        Option::<(TsContractSpec, usize)>::from(RustEnumParser {
                            lines: &lines,
                            start: idx,
                            kind,
                            version,
                            known_types,
                        })
                {
                    specs.push(spec);
                    idx = end_idx + 1;
                    continue;
                }
                if let Some((name, end_idx, fields)) =
                    Option::<ParsedStruct>::from(ParsedStructBlock(&lines, idx))
                {
                    specs.push(TsContractSpec::from(StructContractSpec {
                        name,
                        kind,
                        version,
                        fields: &fields,
                        known_types,
                    }));
                    idx = end_idx + 1;
                    continue;
                }
            }
            idx += 1;
        }
        Self(specs)
    }
}

pub(crate) struct RustFieldParser<'a>(pub(crate) &'a str);

impl From<RustFieldParser<'_>> for Option<(String, String)> {
    fn from(parser: RustFieldParser<'_>) -> Self {
        let trimmed = parser.0.trim();
        if trimmed.is_empty() || trimmed.starts_with("#[") {
            return None;
        }
        let cleaned = trimmed
            .strip_prefix("pub(crate) ")
            .or_else(|| trimmed.strip_prefix("pub(super) "))
            .or_else(|| trimmed.strip_prefix("pub "))
            .unwrap_or(trimmed);
        let (field_name, rest) = cleaned.split_once(':')?;
        let (fname, ftype) = (field_name.trim(), rest.trim().trim_end_matches(',').trim());
        (!fname.is_empty()
            && fname.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !ftype.is_empty())
        .then(|| (fname.to_string(), ftype.to_string()))
    }
}

impl From<RustFieldParser<'_>> for Vec<(String, String)> {
    fn from(parser: RustFieldParser<'_>) -> Self {
        let (mut fields, mut start, mut angle, mut paren) = (Vec::new(), 0usize, 0i32, 0i32);
        for (idx, ch) in parser.0.char_indices() {
            match ch {
                '<' => angle += 1,
                '>' => angle -= 1,
                '(' => paren += 1,
                ')' => paren -= 1,
                ',' if angle == 0 && paren == 0 => {
                    if let Some(part) = parser.0.get(start..idx)
                        && let Some(field) = Option::<(String, String)>::from(RustFieldParser(part))
                    {
                        fields.push(field);
                    }
                    start = idx + 1;
                }
                _ => {}
            }
        }
        if let Some(tail) = parser.0.get(start..)
            && let Some(field) = Option::<(String, String)>::from(RustFieldParser(tail))
        {
            fields.push(field);
        }
        fields
    }
}

struct ParsedStructBlock<'a>(&'a [&'a str], usize);

impl From<ParsedStructBlock<'_>> for Option<ParsedStruct> {
    fn from(input: ParsedStructBlock<'_>) -> Self {
        let (lines, start) = (input.0, input.1);
        let header = lines.get(start)?.trim();
        let name: String = header
            .split_once("struct ")?
            .1
            .chars()
            .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
            .collect();
        if name.is_empty() {
            return None;
        }
        if header.ends_with(';') {
            return Some((name, start, Vec::new()));
        }
        if let Some((_, after_open)) = header.split_once('{')
            && let Some((inline_body, _)) = after_open.rsplit_once('}')
        {
            return Some((
                name,
                start,
                Vec::<(String, String)>::from(RustFieldParser(inline_body)),
            ));
        }
        let (mut fields, mut idx, mut depth) = (Vec::new(), start, 0i32);
        while idx < lines.len() {
            let line = lines[idx].trim();
            for ch in line.chars() {
                depth += i32::from(ch == '{') - i32::from(ch == '}');
            }
            if idx > start
                && depth >= 1
                && let Some(field) = Option::<(String, String)>::from(RustFieldParser(line))
            {
                fields.push(field);
            }
            if depth == 0 && (idx > start || line.contains('}')) {
                return Some((name, idx, fields));
            }
            idx += 1;
        }
        None
    }
}

struct StructContractSpec<'a> {
    name: String,
    kind: TsContractKind,
    version: u16,
    fields: &'a [(String, String)],
    known_types: &'a BTreeSet<String>,
}

impl From<StructContractSpec<'_>> for TsContractSpec {
    fn from(input: StructContractSpec<'_>) -> Self {
        let (mut props, mut required, mut initial) = (Map::new(), Vec::new(), Map::new());
        for (fname, ftype) in input.fields {
            let mapped = MappedRustType::from((ftype.as_str(), input.known_types));
            props.insert(fname.clone(), mapped.schema);
            if !mapped.optional {
                required.push(Value::String(fname.clone()));
            }
            initial.insert(fname.clone(), mapped.default);
        }
        let schema = serde_json::json!({
            "type": "object",
            "required": required,
            "properties": props,
        });
        let wire_id = WireId::from((input.name.as_str(), input.version)).0;
        Self {
            name: input.name,
            id: wire_id,
            kind: input.kind,
            schema,
            initial: (input.kind == TsContractKind::UiState).then_some(Value::Object(initial)),
        }
    }
}
