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
        let mut specs = Vec::new();
        for file in files {
            let source = DxFsIo::read_to_string(&file)?;
            specs.extend(Self::parse_source(&source));
        }
        Ok(specs)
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

    pub(crate) fn parse_source(source: &str) -> Vec<TsContractSpec> {
        let prod = source.split("#[cfg(test)]").next().unwrap_or(source);
        let lines: Vec<&str> = prod.lines().collect();
        let parser = RustStructParser(&lines);
        let mut specs = Vec::new();
        let mut pending_kind: Option<TsContractKind> = None;
        let mut idx = 0usize;
        while idx < lines.len() {
            let trimmed = lines[idx].trim();
            if trimmed.starts_with("#[vmux_api::ui_state") || trimmed.starts_with("#[ui_state") {
                pending_kind = Some(TsContractKind::UiState);
                idx += 1;
                continue;
            }
            if trimmed.starts_with("#[vmux_api::ui_event") || trimmed.starts_with("#[ui_event") {
                pending_kind = Some(TsContractKind::UiEvent);
                idx += 1;
                continue;
            }
            if let Some(kind) = pending_kind
                && !trimmed.starts_with("#[")
                && !trimmed.is_empty()
            {
                pending_kind = None;
                if let Some((name, end_idx, fields)) = parser.parse_struct(idx) {
                    specs.push(RustStructParser::build_spec(name, kind, &fields));
                    idx = end_idx + 1;
                    continue;
                }
            }
            idx += 1;
        }
        specs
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
    ) -> TsContractSpec {
        let mut props = Map::new();
        let mut required = Vec::new();
        let mut initial = Map::new();
        for (fname, ftype) in fields {
            let (schema, is_opt, default_val) = RustTypeMapper(ftype).to_schema();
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
        let wire_id = format!("{}@1", RustTypeMapper(&name).to_snake_case());
        TsContractSpec {
            name,
            id: wire_id,
            kind,
            schema,
            initial: (kind == TsContractKind::UiState).then_some(Value::Object(initial)),
        }
    }
}

struct RustTypeMapper<'a>(&'a str);

impl RustTypeMapper<'_> {
    fn to_schema(&self) -> (Value, bool, Value) {
        let ty = self.0.trim();
        if let Some(inner) = ty.strip_prefix("Option<").and_then(|s| s.strip_suffix('>')) {
            let (inner_schema, _, _) = RustTypeMapper(inner).to_schema();
            return (
                serde_json::json!({ "anyOf": [inner_schema, { "type": "null" }] }),
                true,
                Value::Null,
            );
        }
        if let Some(inner) = ty.strip_prefix("Vec<").and_then(|s| s.strip_suffix('>')) {
            let (inner_schema, _, _) = RustTypeMapper(inner).to_schema();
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
