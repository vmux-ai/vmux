use std::collections::BTreeSet;

use serde_json::{Map, Value};

use crate::ts_codegen::{TsContractKind, TsContractSpec};
use crate::ts_codegen_rust::RustFieldParser;

pub(crate) struct RustEnumParser<'a> {
    pub(crate) lines: &'a [&'a str],
    pub(crate) start: usize,
    pub(crate) kind: TsContractKind,
    pub(crate) version: u16,
    pub(crate) known_types: &'a BTreeSet<String>,
}

impl From<RustEnumParser<'_>> for Option<(TsContractSpec, usize)> {
    fn from(parser: RustEnumParser<'_>) -> Self {
        let header = parser.lines.get(parser.start)?.trim();
        let name: String = header
            .split_once("enum ")?
            .1
            .chars()
            .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
            .collect();
        if name.is_empty() {
            return None;
        }
        let (body, end_idx) =
            Option::<(String, usize)>::from(BracedEnumBody(parser.lines, parser.start))?;
        let branches: Vec<Value> = Vec::<&str>::from(VariantSlices(&body))
            .into_iter()
            .filter_map(|raw| Option::<Value>::from(RustVariantParser(raw, parser.known_types)))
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
        let wire_id = WireId::from((name.as_str(), parser.version)).0;
        Some((
            TsContractSpec {
                name,
                id: wire_id,
                kind: parser.kind,
                schema,
                initial: None,
            },
            end_idx,
        ))
    }
}

struct BracedEnumBody<'a>(&'a [&'a str], usize);

impl From<BracedEnumBody<'_>> for Option<(String, usize)> {
    fn from(input: BracedEnumBody<'_>) -> Self {
        let (mut body, mut depth, mut opened) = (String::new(), 0i32, false);
        for (idx, raw) in input.0.iter().enumerate().skip(input.1) {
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

struct VariantSlices<'a>(&'a str);

impl<'a> From<VariantSlices<'a>> for Vec<&'a str> {
    fn from(input: VariantSlices<'a>) -> Self {
        let body = input.0;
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
}

struct RustVariantParser<'a>(&'a str, &'a BTreeSet<String>);

impl From<RustVariantParser<'_>> for Option<Value> {
    fn from(parser: RustVariantParser<'_>) -> Self {
        let variant = parser.0.trim();
        let known_types = parser.1;
        if variant == "}" || variant.is_empty() {
            return None;
        }
        if let Some((vname, rest)) = variant.split_once('(') {
            let vname = vname.trim();
            let inner = rest.rsplit_once(')').map_or(rest, |(a, _)| a).trim();
            let inner_schema = MappedRustType::from((inner, known_types)).schema;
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
            for (fname, ftype) in Vec::<(String, String)>::from(RustFieldParser(body)) {
                let mapped = MappedRustType::from((ftype.as_str(), known_types));
                props.insert(fname.clone(), mapped.schema);
                if !mapped.optional {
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

pub(crate) struct MappedRustType {
    pub(crate) schema: Value,
    pub(crate) optional: bool,
    pub(crate) default: Value,
}

impl From<(&str, &BTreeSet<String>)> for MappedRustType {
    fn from((raw, known_types): (&str, &BTreeSet<String>)) -> Self {
        let ty = raw.trim();
        if let Some(inner) = ty.strip_prefix("Option<").and_then(|s| s.strip_suffix('>')) {
            let inner_schema = Self::from((inner, known_types)).schema;
            return Self {
                schema: serde_json::json!({ "anyOf": [inner_schema, { "type": "null" }] }),
                optional: true,
                default: Value::Null,
            };
        }
        if let Some(inner) = ty.strip_prefix("Vec<").and_then(|s| s.strip_suffix('>')) {
            let inner_schema = Self::from((inner, known_types)).schema;
            return Self {
                schema: serde_json::json!({ "type": "array", "items": inner_schema }),
                optional: false,
                default: serde_json::json!([]),
            };
        }
        let (schema, default) = match ty {
            "String" | "&str" => (
                serde_json::json!({ "type": "string" }),
                Value::String(String::new()),
            ),
            "bool" => (serde_json::json!({ "type": "boolean" }), Value::Bool(false)),
            "i8" | "i16" | "i32" | "i64" | "isize" | "u8" | "u16" | "u32" | "u64" | "usize" => (
                serde_json::json!({ "type": "integer" }),
                serde_json::json!(0),
            ),
            "f32" | "f64" => (
                serde_json::json!({ "type": "number" }),
                serde_json::json!(0),
            ),
            other if known_types.contains(other) => {
                (serde_json::json!({ "$ref": other }), serde_json::json!({}))
            }
            _ => (
                serde_json::json!({ "type": "object" }),
                serde_json::json!({}),
            ),
        };
        Self {
            schema,
            optional: false,
            default,
        }
    }
}

pub(crate) struct WireId(pub(crate) String);

impl From<(&str, u16)> for WireId {
    fn from((name, version): (&str, u16)) -> Self {
        let chars: Vec<char> = name.chars().collect();
        let mut snake = String::new();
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
                    snake.push('_');
                }
                snake.push(ch.to_ascii_lowercase());
            } else {
                snake.push(ch);
            }
        }
        let stem = snake
            .strip_suffix("_request")
            .or_else(|| snake.strip_suffix("_event"))
            .unwrap_or(&snake);
        Self(format!("{stem}@{version}"))
    }
}
