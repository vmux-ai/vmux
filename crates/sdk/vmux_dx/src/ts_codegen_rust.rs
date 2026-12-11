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

struct RustAttrScanner<'a>(&'a [&'a str]);

impl RustAttrScanner<'_> {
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

    fn consume(&self, start: usize) -> (String, usize) {
        let (mut depth, mut combined, mut idx) = (0i32, String::new(), start);
        while idx < self.0.len() {
            let trimmed = self.0[idx].trim();
            if !combined.is_empty() {
                combined.push(' ');
            }
            combined.push_str(trimmed);
            for ch in trimmed.chars() {
                depth += i32::from(ch == '[') - i32::from(ch == ']');
            }
            if depth <= 0 {
                return (combined, idx + 1);
            }
            idx += 1;
        }
        (combined, self.0.len())
    }

    fn parse_version(attr: &str) -> u16 {
        attr.split_once("version")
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
            .unwrap_or(1)
    }
}

struct RustSourceScanner<'a>(&'a str);

impl RustSourceScanner<'_> {
    fn collect_names(&self, known: &mut BTreeSet<String>) {
        let prod = self.0.split("#[cfg(test)]").next().unwrap_or(self.0);
        let lines: Vec<&str> = prod.lines().collect();
        let attrs = RustAttrScanner(&lines);
        let (mut pending, mut idx) = (false, 0usize);
        while idx < lines.len() {
            let trimmed = lines[idx].trim();
            if trimmed.starts_with("#[") {
                pending |= RustAttrScanner::detect_kind(trimmed).is_some();
                idx = attrs.consume(idx).1;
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
    }

    fn parse(&self, known_types: &BTreeSet<String>, specs: &mut Vec<TsContractSpec>) {
        let prod = self.0.split("#[cfg(test)]").next().unwrap_or(self.0);
        let lines: Vec<&str> = prod.lines().collect();
        let attrs = RustAttrScanner(&lines);
        let (struct_parser, enum_parser) = (RustStructParser(&lines), RustEnumParser(&lines));
        let (mut pending, mut idx): (Option<(TsContractKind, u16)>, usize) = (None, 0);
        while idx < lines.len() {
            let trimmed = lines[idx].trim();
            if trimmed.starts_with("#[") {
                let (attr_text, next_idx) = attrs.consume(idx);
                if let Some(kind) = RustAttrScanner::detect_kind(trimmed) {
                    pending = Some((kind, RustAttrScanner::parse_version(&attr_text)));
                }
                idx = next_idx;
                continue;
            }
            if let Some((kind, version)) = pending
                && !trimmed.is_empty()
            {
                pending = None;
                if trimmed.contains("enum ")
                    && let Some((spec, end_idx)) =
                        enum_parser.parse_enum(idx, kind, version, known_types)
                {
                    specs.push(spec);
                    idx = end_idx + 1;
                    continue;
                }
                if let Some((name, end_idx, fields)) = struct_parser.parse_struct(idx) {
                    specs.push(RustStructParser::build_spec(
                        name,
                        kind,
                        version,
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

struct RustFieldParser<'a>(&'a str);

impl RustFieldParser<'_> {
    fn parse_entry(&self) -> Option<(String, String)> {
        let trimmed = self.0.trim();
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

    fn parse_inline(&self) -> Vec<(String, String)> {
        let (mut fields, mut start, mut angle, mut paren) = (Vec::new(), 0usize, 0i32, 0i32);
        for (idx, ch) in self.0.char_indices() {
            match ch {
                '<' => angle += 1,
                '>' => angle -= 1,
                '(' => paren += 1,
                ')' => paren -= 1,
                ',' if angle == 0 && paren == 0 => {
                    if let Some(part) = self.0.get(start..idx)
                        && let Some(field) = RustFieldParser(part).parse_entry()
                    {
                        fields.push(field);
                    }
                    start = idx + 1;
                }
                _ => {}
            }
        }
        if let Some(tail) = self.0.get(start..)
            && let Some(field) = RustFieldParser(tail).parse_entry()
        {
            fields.push(field);
        }
        fields
    }
}

struct RustStructParser<'a>(&'a [&'a str]);

impl RustStructParser<'_> {
    fn parse_struct(&self, start: usize) -> Option<ParsedStruct> {
        let header = self.0.get(start)?.trim();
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
            return Some((name, start, RustFieldParser(inline_body).parse_inline()));
        }
        let (mut fields, mut idx, mut depth) = (Vec::new(), start, 0i32);
        while idx < self.0.len() {
            let line = self.0[idx].trim();
            for ch in line.chars() {
                depth += i32::from(ch == '{') - i32::from(ch == '}');
            }
            if idx > start
                && depth >= 1
                && let Some(field) = RustFieldParser(line).parse_entry()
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

    fn build_spec(
        name: String,
        kind: TsContractKind,
        version: u16,
        fields: &[(String, String)],
        known_types: &BTreeSet<String>,
    ) -> TsContractSpec {
        let (mut props, mut required, mut initial) = (Map::new(), Vec::new(), Map::new());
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
        let wire_id = RustTypeMapper(&name, known_types).wire_id(version);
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
        version: u16,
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
                let wire_id = RustTypeMapper(&name, known_types).wire_id(version);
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

    fn wire_id(&self, version: u16) -> String {
        let snake = self.to_snake_case();
        let stem = snake
            .strip_suffix("_request")
            .or_else(|| snake.strip_suffix("_event"))
            .unwrap_or(&snake);
        format!("{stem}@{version}")
    }

    fn to_snake_case(&self) -> String {
        let chars: Vec<char> = self.0.chars().collect();
        let mut out = String::new();
        for (idx, &ch) in chars.iter().enumerate() {
            if ch.is_ascii_uppercase() {
                let prev = idx.checked_sub(1).and_then(|i| chars.get(i)).copied();
                let next = chars.get(idx + 1).copied();
                let boundary = match prev {
                    None | Some('_') => false,
                    Some(p) if p.is_ascii_lowercase() || p.is_ascii_digit() => true,
                    Some(p) if p.is_ascii_uppercase() => {
                        next.is_some_and(|n| n.is_ascii_lowercase())
                    }
                    _ => false,
                };
                if boundary {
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
