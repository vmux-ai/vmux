use std::collections::BTreeSet;

use serde_json::{Map, Value};

use crate::ts_codegen::{TsContractKind, TsContractSpec};
use crate::ts_codegen_rust::RustFieldParser;

pub(crate) struct RustEnumParser<'a>(pub(crate) &'a [&'a str]);

impl RustEnumParser<'_> {
    pub(crate) fn parse_enum(
        &self,
        start: usize,
        kind: TsContractKind,
        version: u16,
        known_types: &BTreeSet<String>,
    ) -> Option<(TsContractSpec, usize)> {
        let header = self.0.get(start)?.trim();
        let name: String = header
            .split_once("enum ")?
            .1
            .chars()
            .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
            .collect();
        if name.is_empty() {
            return None;
        }
        let (body, end_idx) = Self::collect_braced_body(self.0, start)?;
        let branches: Vec<Value> = RustVariantParser::split_variants(&body)
            .into_iter()
            .filter_map(|raw| RustVariantParser(raw, known_types).parse())
            .collect();
        let schema = if !branches.is_empty() && branches.iter().all(|b| b.get("const").is_some()) {
            let vals: Vec<Value> = branches
                .iter()
                .filter_map(|b| b.get("const").cloned())
                .collect();
            serde_json::json!({ "enum": vals })
        } else {
            serde_json::json!({ "oneOf": branches })
        };
        let wire_id = RustTypeMapper(&name, known_types).wire_id(version);
        Some((
            TsContractSpec {
                name,
                id: wire_id,
                kind,
                schema,
                initial: None,
            },
            end_idx,
        ))
    }

    fn collect_braced_body(lines: &[&str], start: usize) -> Option<(String, usize)> {
        let (mut body, mut depth, mut opened) = (String::new(), 0i32, false);
        for (idx, raw) in lines.iter().enumerate().skip(start) {
            let trimmed = raw.trim();
            if trimmed.starts_with("#[") && depth == 1 {
                continue;
            }
            for ch in trimmed.chars() {
                if ch == '{' {
                    depth += 1;
                    if !opened {
                        opened = true;
                        continue;
                    }
                } else if ch == '}' {
                    depth -= 1;
                    if opened && depth == 0 {
                        return Some((body, idx));
                    }
                }
                if opened {
                    body.push(ch);
                }
            }
            if opened {
                body.push(' ');
            }
        }
        None
    }
}

struct RustVariantParser<'a>(&'a str, &'a BTreeSet<String>);

impl RustVariantParser<'_> {
    fn split_variants(body: &str) -> Vec<&str> {
        let (mut out, mut start, mut brace, mut paren, mut angle) =
            (Vec::new(), 0usize, 0i32, 0i32, 0i32);
        for (idx, ch) in body.char_indices() {
            match ch {
                '{' => brace += 1,
                '}' => brace -= 1,
                '(' => paren += 1,
                ')' => paren -= 1,
                '<' => angle += 1,
                '>' => angle -= 1,
                ',' if brace == 0 && paren == 0 && angle == 0 => {
                    if let Some(seg) = body.get(start..idx) {
                        out.push(seg.trim());
                    }
                    start = idx + 1;
                }
                _ => {}
            }
        }
        if let Some(tail) = body.get(start..)
            && !tail.trim().is_empty()
        {
            out.push(tail.trim());
        }
        out
    }

    fn parse(&self) -> Option<Value> {
        let variant = self.0.trim();
        let known_types = self.1;
        if variant == "}" || variant.is_empty() {
            return None;
        }
        if let Some((vname, rest)) = variant.split_once('(') {
            let vname = vname.trim();
            let inner = rest.rsplit_once(')').map_or(rest, |(a, _)| a).trim();
            let (inner_schema, _, _) = RustTypeMapper(inner, known_types).to_schema();
            return Some(serde_json::json!({
                "type": "object",
                "required": [vname],
                "properties": { vname: inner_schema },
            }));
        }
        if let Some((vname, rest)) = variant.split_once('{') {
            let vname = vname.trim();
            let body = rest.rsplit_once('}').map_or(rest, |(a, _)| a).trim();
            let (mut props, mut req) = (Map::new(), Vec::new());
            for (fname, ftype) in RustFieldParser(body).parse_inline() {
                let (fschema, is_opt, _) = RustTypeMapper(&ftype, known_types).to_schema();
                props.insert(fname.clone(), fschema);
                if !is_opt {
                    req.push(Value::String(fname));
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

pub(crate) struct RustTypeMapper<'a>(pub(crate) &'a str, pub(crate) &'a BTreeSet<String>);

impl RustTypeMapper<'_> {
    pub(crate) fn to_schema(&self) -> (Value, bool, Value) {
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

    pub(crate) fn wire_id(&self, version: u16) -> String {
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
