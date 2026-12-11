use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::Result;
use crate::driver::fs::DxFsIo;
use crate::ts_codegen::{TsContractKind, TsContractSpec};

type ParsedStruct = (String, usize, Vec<(String, String)>);

pub(crate) struct RustContractScanner<'a>(pub(crate) &'a Path);

impl RustContractScanner<'_> {
    pub(crate) fn scan(&self) -> Result<Vec<TsContractSpec>> {
        let mut files = Vec::new();
        if self.0.is_file() {
            files.push(self.0.to_path_buf());
        } else {
            Self::collect_rs(self.0, &mut files);
        }
        files.sort();
        let mut sources = Vec::new();
        for file in files {
            sources.push(DxFsIo::read_to_string(&file)?);
        }
        Ok(Self::parse_sources(&sources))
    }

    fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = DxFsIo::read_dir_paths(dir) else {
            return;
        };
        for path in entries {
            if path.is_dir() {
                if path.file_name().and_then(|n| n.to_str()) == Some("target") {
                    continue;
                }
                Self::collect_rs(&path, out);
            } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn parse_source(source: &str) -> Vec<TsContractSpec> {
        Self::parse_sources(&[source.to_string()])
    }

    pub(crate) fn parse_sources(sources: &[String]) -> Vec<TsContractSpec> {
        let mut known_types = BTreeSet::new();
        for source in sources {
            RustSourceScanner(source).collect_names(&mut known_types);
        }
        let mut specs = Vec::new();
        for source in sources {
            RustSourceScanner(source).parse(&known_types, &mut specs);
        }
        specs
    }
}

struct RustSourceScanner<'a>(&'a str);

impl RustSourceScanner<'_> {
    fn detect_kind(trimmed: &str) -> Option<TsContractKind> {
        if trimmed.starts_with("#[vmux_api::ui_state") || trimmed.starts_with("#[ui_state") {
            return Some(TsContractKind::UiState);
        }
        if trimmed.starts_with("#[vmux_api::ui_event") || trimmed.starts_with("#[ui_event") {
            return Some(TsContractKind::UiEvent);
        }
        if trimmed.starts_with("#[vmux_api::contract") || trimmed.starts_with("#[contract") {
            return Some(TsContractKind::Contract);
        }
        None
    }

    fn collect_names(&self, known: &mut BTreeSet<String>) {
        let prod = self.0.split("#[cfg(test)]").next().unwrap_or(self.0);
        let mut pending = false;
        for line in prod.lines() {
            let trimmed = line.trim();
            if Self::detect_kind(trimmed).is_some() {
                pending = true;
                continue;
            }
            if pending && !trimmed.starts_with("#[") && !trimmed.is_empty() {
                pending = false;
                let rest = trimmed
                    .split_once("struct ")
                    .or_else(|| trimmed.split_once("enum "))
                    .map(|(_, r)| r);
                if let Some(after) = rest {
                    let name: String = after
                        .chars()
                        .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                        .collect();
                    if !name.is_empty() {
                        known.insert(name);
                    }
                }
            }
        }
    }

    fn parse(&self, known_types: &BTreeSet<String>, specs: &mut Vec<TsContractSpec>) {
        let prod = self.0.split("#[cfg(test)]").next().unwrap_or(self.0);
        let lines: Vec<&str> = prod.lines().collect();
        let struct_parser = RustStructParser(&lines);
        let enum_parser = RustEnumParser(&lines);
        let mut pending_kind: Option<TsContractKind> = None;
        let mut idx = 0usize;
        while idx < lines.len() {
            let trimmed = lines[idx].trim();
            if let Some(kind) = Self::detect_kind(trimmed) {
                pending_kind = Some(kind);
                idx += 1;
                continue;
            }
            if let Some(kind) = pending_kind
                && !trimmed.starts_with("#[")
                && !trimmed.is_empty()
            {
                pending_kind = None;
                if trimmed.contains("enum ")
                    && let Some((spec, end_idx)) = enum_parser.parse_enum(idx, kind, known_types)
                {
                    specs.push(spec);
                    idx = end_idx + 1;
                    continue;
                }
                if let Some((name, end_idx, fields)) = struct_parser.parse_struct(idx) {
                    specs.push(RustStructParser::build_spec(
                        name,
                        kind,
                        &fields,
                        known_types,
                    ));
                    idx = end_idx + 1;
                    continue;
                }
            }
            idx += 1;
        }
    }
}

struct RustStructParser<'a>(&'a [&'a str]);

impl RustStructParser<'_> {
    fn parse_struct(&self, start: usize) -> Option<ParsedStruct> {
        let header = self.0.get(start)?.trim();
        let after_struct = header.split_once("struct ")?.1;
        let name: String = after_struct
            .chars()
            .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
            .collect();
        if name.is_empty() {
            return None;
        }
        if header.ends_with(';') {
            return Some((name, start, Vec::new()));
        }
        let mut fields = Vec::new();
        let mut idx = start;
        let mut depth = 0i32;
        while idx < self.0.len() {
            let line = self.0[idx].trim();
            for ch in line.chars() {
                if ch == '{' {
                    depth += 1;
                } else if ch == '}' {
                    depth -= 1;
                }
            }
            if idx > start && depth >= 1 && !line.starts_with("#[") && !line.is_empty() {
                let cleaned = line
                    .strip_prefix("pub(crate) ")
                    .or_else(|| line.strip_prefix("pub(super) "))
                    .or_else(|| line.strip_prefix("pub "))
                    .unwrap_or(line);
                if let Some((field_name, rest)) = cleaned.split_once(':') {
                    let fname = field_name.trim();
                    let ftype = rest.trim().trim_end_matches(',').trim();
                    if !fname.is_empty()
                        && fname.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                        && !ftype.is_empty()
                    {
                        fields.push((fname.to_string(), ftype.to_string()));
                    }
                }
            }
            if depth == 0 && (idx > start || line.contains('}')) {
                return Some((name, idx, fields));
            }
            idx += 1;
        }
        None
    }

    fn build_spec(
        name: String,
        kind: TsContractKind,
        fields: &[(String, String)],
        known_types: &BTreeSet<String>,
    ) -> TsContractSpec {
        let mut props = Map::new();
        let mut required = Vec::new();
        let mut initial = Map::new();
        for (fname, ftype) in fields {
            let (schema, is_opt, default_val) = RustTypeMapper(ftype, known_types).to_schema();
            props.insert(fname.clone(), schema);
            if !is_opt {
                required.push(Value::String(fname.clone()));
            }
            initial.insert(fname.clone(), default_val);
        }
        let schema = serde_json::json!({
            "type": "object",
            "required": required,
            "properties": props,
        });
        let wire_id = format!("{}@1", RustTypeMapper(&name, known_types).to_snake_case());
        TsContractSpec {
            name,
            id: wire_id,
            kind,
            schema,
            initial: (kind == TsContractKind::UiState).then_some(Value::Object(initial)),
        }
    }
}

struct RustEnumParser<'a>(&'a [&'a str]);

impl RustEnumParser<'_> {
    fn parse_enum(
        &self,
        start: usize,
        kind: TsContractKind,
        known_types: &BTreeSet<String>,
    ) -> Option<(TsContractSpec, usize)> {
        let header = self.0.get(start)?.trim();
        let after_enum = header.split_once("enum ")?.1;
        let name: String = after_enum
            .chars()
            .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
            .collect();
        if name.is_empty() {
            return None;
        }
        let mut branches = Vec::new();
        let mut idx = start;
        let mut depth = 0i32;
        while idx < self.0.len() {
            let line = self.0[idx].trim();
            let prev_depth = depth;
            for ch in line.chars() {
                if ch == '{' {
                    depth += 1;
                } else if ch == '}' {
                    depth -= 1;
                }
            }
            if idx > start && prev_depth == 1 && !line.starts_with("#[") && !line.is_empty() {
                let variant = line.trim_end_matches(',').trim();
                if let Some(branch) = RustVariantParser(variant, known_types).parse() {
                    branches.push(branch);
                }
            }
            if depth == 0 && (idx > start || line.contains('}')) {
                let schema = if branches.iter().all(|b| b.get("const").is_some()) {
                    let vals: Vec<Value> = branches
                        .iter()
                        .filter_map(|b| b.get("const").cloned())
                        .collect();
                    serde_json::json!({ "enum": vals })
                } else {
                    serde_json::json!({ "oneOf": branches })
                };
                let wire_id = format!("{}@1", RustTypeMapper(&name, known_types).to_snake_case());
                return Some((
                    TsContractSpec {
                        name,
                        id: wire_id,
                        kind,
                        schema,
                        initial: None,
                    },
                    idx,
                ));
            }
            idx += 1;
        }
        None
    }
}

struct RustVariantParser<'a>(&'a str, &'a BTreeSet<String>);

impl RustVariantParser<'_> {
    fn parse(&self) -> Option<Value> {
        let variant = self.0;
        let known_types = self.1;
        if variant == "}" || variant.is_empty() {
            return None;
        }
        if let Some((vname, rest)) = variant.split_once('(') {
            let vname = vname.trim();
            let inner = rest.trim_end_matches(')').trim();
            let (inner_schema, _, _) = RustTypeMapper(inner, known_types).to_schema();
            return Some(serde_json::json!({
                "type": "object",
                "required": [vname],
                "properties": { vname: inner_schema },
            }));
        }
        if let Some((vname, rest)) = variant.split_once('{') {
            let vname = vname.trim();
            let body = rest.trim_end_matches('}').trim();
            let mut props = Map::new();
            let mut req = Vec::new();
            for pair in body.split(',') {
                if let Some((f, t)) = pair.split_once(':') {
                    let fname = f.trim();
                    let (fschema, is_opt, _) = RustTypeMapper(t.trim(), known_types).to_schema();
                    props.insert(fname.to_string(), fschema);
                    if !is_opt {
                        req.push(Value::String(fname.to_string()));
                    }
                }
            }
            return Some(serde_json::json!({
                "type": "object",
                "required": [vname],
                "properties": {
                    vname: { "type": "object", "required": req, "properties": props }
                },
            }));
        }
        let ident: String = variant
            .chars()
            .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
            .collect();
        (!ident.is_empty()).then(|| serde_json::json!({ "const": ident }))
    }
}

struct RustTypeMapper<'a>(&'a str, &'a BTreeSet<String>);

impl RustTypeMapper<'_> {
    fn to_schema(&self) -> (Value, bool, Value) {
        let ty = self.0.trim();
        if let Some(inner) = ty.strip_prefix("Option<").and_then(|s| s.strip_suffix('>')) {
            let (inner_schema, _, _) = RustTypeMapper(inner, self.1).to_schema();
            return (
                serde_json::json!({ "anyOf": [inner_schema, { "type": "null" }] }),
                true,
                Value::Null,
            );
        }
        if let Some(inner) = ty.strip_prefix("Vec<").and_then(|s| s.strip_suffix('>')) {
            let (inner_schema, _, _) = RustTypeMapper(inner, self.1).to_schema();
            return (
                serde_json::json!({ "type": "array", "items": inner_schema }),
                false,
                serde_json::json!([]),
            );
        }
        match ty {
            "String" | "&str" => (
                serde_json::json!({ "type": "string" }),
                false,
                Value::String(String::new()),
            ),
            "bool" => (
                serde_json::json!({ "type": "boolean" }),
                false,
                Value::Bool(false),
            ),
            "i8" | "i16" | "i32" | "i64" | "isize" | "u8" | "u16" | "u32" | "u64" | "usize" => (
                serde_json::json!({ "type": "integer" }),
                false,
                serde_json::json!(0),
            ),
            "f32" | "f64" => (
                serde_json::json!({ "type": "number" }),
                false,
                serde_json::json!(0),
            ),
            other if self.1.contains(other) => (
                serde_json::json!({ "$ref": other }),
                false,
                serde_json::json!({}),
            ),
            _ => (
                serde_json::json!({ "type": "object" }),
                false,
                serde_json::json!({}),
            ),
        }
    }

    fn to_snake_case(&self) -> String {
        let mut out = String::new();
        for (idx, ch) in self.0.chars().enumerate() {
            if ch.is_ascii_uppercase() {
                if idx > 0 {
                    out.push('_');
                }
                out.push(ch.to_ascii_lowercase());
            } else {
                out.push(ch);
            }
        }
        out
    }
}
