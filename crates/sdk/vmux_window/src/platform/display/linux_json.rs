use std::str::from_utf8;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum JsonValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    pub(crate) fn field(&self, key: &str) -> Option<&Self> {
        let Self::Object(entries) = self else {
            return None;
        };
        entries
            .iter()
            .find_map(|(name, value)| (name == key).then_some(value))
    }

    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value.as_str()),
            _ => None,
        }
    }

    pub(crate) fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(value) => Some(*value),
            _ => None,
        }
    }

    pub(crate) fn as_i64(&self) -> Option<i64> {
        self.as_f64().map(|value| value.round() as i64)
    }

    pub(crate) fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub(crate) fn as_array(&self) -> Option<&[Self]> {
        match self {
            Self::Array(items) => Some(items.as_slice()),
            _ => None,
        }
    }
}

struct JsonCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct JsonString(String);

impl TryFrom<&mut JsonCursor<'_>> for JsonString {
    type Error = String;

    fn try_from(cursor: &mut JsonCursor<'_>) -> Result<Self, Self::Error> {
        if cursor.bytes.get(cursor.pos).copied() != Some(b'"') {
            return Err("expected '\"'".to_string());
        }
        cursor.pos += 1;
        let mut out = String::new();
        while let Some(&byte) = cursor.bytes.get(cursor.pos) {
            cursor.pos += 1;
            match byte {
                b'"' => return Ok(Self(out)),
                b'\\' => {
                    let esc = cursor
                        .bytes
                        .get(cursor.pos)
                        .copied()
                        .ok_or_else(|| "unterminated escape".to_string())?;
                    cursor.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let end = cursor.pos + 4;
                            let hex = cursor
                                .bytes
                                .get(cursor.pos..end)
                                .and_then(|slice| from_utf8(slice).ok())
                                .ok_or_else(|| "invalid unicode escape".to_string())?;
                            let code = u32::from_str_radix(hex, 16)
                                .map_err(|_| "invalid unicode hex".to_string())?;
                            cursor.pos = end;
                            out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                        }
                        other => out.push(other as char),
                    }
                }
                _ => {
                    let start = cursor.pos - 1;
                    while let Some(&next) = cursor.bytes.get(cursor.pos) {
                        if next == b'"' || next == b'\\' {
                            break;
                        }
                        cursor.pos += 1;
                    }
                    let chunk = from_utf8(&cursor.bytes[start..cursor.pos])
                        .map_err(|_| "invalid utf-8 in json string".to_string())?;
                    out.push_str(chunk);
                }
            }
        }
        Err("unterminated json string".to_string())
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct JsonNumber(f64);

impl TryFrom<&mut JsonCursor<'_>> for JsonNumber {
    type Error = String;

    fn try_from(cursor: &mut JsonCursor<'_>) -> Result<Self, Self::Error> {
        let start = cursor.pos;
        while let Some(&byte) = cursor.bytes.get(cursor.pos) {
            if byte.is_ascii_digit() || matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E') {
                cursor.pos += 1;
            } else {
                break;
            }
        }
        let slice = from_utf8(&cursor.bytes[start..cursor.pos])
            .map_err(|_| "invalid number utf-8".to_string())?;
        let value = slice
            .parse::<f64>()
            .map_err(|_| format!("invalid json number `{slice}`"))?;
        Ok(Self(value))
    }
}

impl TryFrom<&mut JsonCursor<'_>> for JsonValue {
    type Error = String;

    fn try_from(cursor: &mut JsonCursor<'_>) -> Result<Self, Self::Error> {
        let skip_ws = |cursor: &mut JsonCursor<'_>| {
            while matches!(
                cursor.bytes.get(cursor.pos),
                Some(b' ' | b'\t' | b'\r' | b'\n')
            ) {
                cursor.pos += 1;
            }
        };
        skip_ws(cursor);
        let Some(byte) = cursor.bytes.get(cursor.pos).copied() else {
            return Err("unexpected end of json".to_string());
        };
        match byte {
            b'"' => Ok(Self::String(JsonString::try_from(cursor)?.0)),
            b'-' | b'0'..=b'9' => Ok(Self::Number(JsonNumber::try_from(cursor)?.0)),
            b't' if cursor.bytes[cursor.pos..].starts_with(b"true") => {
                cursor.pos += 4;
                Ok(Self::Bool(true))
            }
            b'f' if cursor.bytes[cursor.pos..].starts_with(b"false") => {
                cursor.pos += 5;
                Ok(Self::Bool(false))
            }
            b'n' if cursor.bytes[cursor.pos..].starts_with(b"null") => {
                cursor.pos += 4;
                Ok(Self::Null)
            }
            b'[' => {
                cursor.pos += 1;
                let mut items = Vec::new();
                skip_ws(cursor);
                if cursor.bytes.get(cursor.pos).copied() == Some(b']') {
                    cursor.pos += 1;
                    return Ok(Self::Array(items));
                }
                loop {
                    items.push(Self::try_from(&mut *cursor)?);
                    skip_ws(cursor);
                    match cursor.bytes.get(cursor.pos).copied() {
                        Some(b',') => cursor.pos += 1,
                        Some(b']') => {
                            cursor.pos += 1;
                            return Ok(Self::Array(items));
                        }
                        _ => return Err("expected ',' or ']' in json array".to_string()),
                    }
                }
            }
            b'{' => {
                cursor.pos += 1;
                let mut entries = Vec::new();
                skip_ws(cursor);
                if cursor.bytes.get(cursor.pos).copied() == Some(b'}') {
                    cursor.pos += 1;
                    return Ok(Self::Object(entries));
                }
                loop {
                    skip_ws(cursor);
                    let key = JsonString::try_from(&mut *cursor)?.0;
                    skip_ws(cursor);
                    if cursor.bytes.get(cursor.pos).copied() != Some(b':') {
                        return Err("expected ':' in json object".to_string());
                    }
                    cursor.pos += 1;
                    let value = Self::try_from(&mut *cursor)?;
                    entries.push((key, value));
                    skip_ws(cursor);
                    match cursor.bytes.get(cursor.pos).copied() {
                        Some(b',') => cursor.pos += 1,
                        Some(b'}') => {
                            cursor.pos += 1;
                            return Ok(Self::Object(entries));
                        }
                        _ => return Err("expected ',' or '}' in json object".to_string()),
                    }
                }
            }
            other => Err(format!("unexpected json byte 0x{other:02X}")),
        }
    }
}

impl TryFrom<&str> for JsonValue {
    type Error = String;

    fn try_from(input: &str) -> Result<Self, Self::Error> {
        let mut cursor = JsonCursor {
            bytes: input.as_bytes(),
            pos: 0,
        };
        let value = Self::try_from(&mut cursor)?;
        while matches!(
            cursor.bytes.get(cursor.pos),
            Some(b' ' | b'\t' | b'\r' | b'\n')
        ) {
            cursor.pos += 1;
        }
        if cursor.pos != cursor.bytes.len() {
            return Err("trailing tokens after json value".to_string());
        }
        Ok(value)
    }
}
