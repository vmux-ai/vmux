use std::fmt;
use std::str::FromStr;

use super::{REPLAY_SCRIPT_VERSION, ReplayScript, ReplayScriptError, ReplayScriptRon, TraceStep};

struct RonCursor<'a> {
    input: &'a str,
    offset: usize,
}

struct RonWhitespace;

impl From<&mut RonCursor<'_>> for RonWhitespace {
    fn from(cursor: &mut RonCursor<'_>) -> Self {
        let rest = cursor.input.get(cursor.offset..).unwrap_or("");
        let mut consumed = 0usize;
        for ch in rest.chars() {
            if ch.is_whitespace() {
                consumed += ch.len_utf8();
            } else {
                break;
            }
        }
        cursor.offset += consumed;
        Self
    }
}

struct RonPunct;

impl TryFrom<(&mut RonCursor<'_>, char, &'static str)> for RonPunct {
    type Error = ReplayScriptError;

    fn try_from(
        (cursor, target, expected): (&mut RonCursor<'_>, char, &'static str),
    ) -> Result<Self, Self::Error> {
        let _ = RonWhitespace::from(&mut *cursor);
        let rest = cursor.input.get(cursor.offset..).unwrap_or("");
        let Some(ch) = rest.chars().next() else {
            return Err(ReplayScriptError::UnexpectedEof { expected });
        };
        if ch != target {
            return Err(ReplayScriptError::UnexpectedToken {
                expected,
                found: ch.to_string(),
                offset: cursor.offset,
            });
        }
        cursor.offset += ch.len_utf8();
        Ok(Self)
    }
}

struct RonIdent<'a>(&'a str);

impl<'a> TryFrom<(&mut RonCursor<'a>, &'static str)> for RonIdent<'a> {
    type Error = ReplayScriptError;

    fn try_from(
        (cursor, expected): (&mut RonCursor<'a>, &'static str),
    ) -> Result<Self, Self::Error> {
        let _ = RonWhitespace::from(&mut *cursor);
        let start = cursor.offset;
        let rest = cursor.input.get(start..).unwrap_or("");
        let Some(first) = rest.chars().next() else {
            return Err(ReplayScriptError::UnexpectedEof { expected });
        };
        if !(first.is_ascii_alphabetic() || first == '_') {
            return Err(ReplayScriptError::UnexpectedToken {
                expected,
                found: first.to_string(),
                offset: start,
            });
        }
        let mut len = first.len_utf8();
        for ch in rest.get(len..).unwrap_or("").chars() {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                len += ch.len_utf8();
            } else {
                break;
            }
        }
        cursor.offset = start + len;
        Ok(Self(cursor.input.get(start..cursor.offset).unwrap_or("")))
    }
}

struct RonUint(u64);

impl TryFrom<(&mut RonCursor<'_>, &'static str)> for RonUint {
    type Error = ReplayScriptError;

    fn try_from((cursor, field): (&mut RonCursor<'_>, &'static str)) -> Result<Self, Self::Error> {
        let _ = RonWhitespace::from(&mut *cursor);
        let start = cursor.offset;
        let rest = cursor.input.get(start..).unwrap_or("");
        let Some(first) = rest.chars().next() else {
            return Err(ReplayScriptError::UnexpectedEof {
                expected: "unsigned integer",
            });
        };
        if !first.is_ascii_digit() {
            return Err(ReplayScriptError::UnexpectedToken {
                expected: "unsigned integer",
                found: first.to_string(),
                offset: start,
            });
        }
        let mut len = 0usize;
        for ch in rest.chars() {
            if ch.is_ascii_digit() || ch == '_' {
                len += ch.len_utf8();
            } else {
                break;
            }
        }
        let raw = rest.get(..len).unwrap_or("");
        let cleaned: String = raw.chars().filter(|&ch| ch != '_').collect();
        let value = cleaned
            .parse::<u64>()
            .map_err(|_| ReplayScriptError::InvalidInteger {
                field,
                raw: raw.to_string(),
            })?;
        cursor.offset = start + len;
        Ok(Self(value))
    }
}

struct RonUnicodeEscape(char);

impl TryFrom<(&mut RonCursor<'_>, usize)> for RonUnicodeEscape {
    type Error = ReplayScriptError;

    fn try_from((cursor, escape_offset): (&mut RonCursor<'_>, usize)) -> Result<Self, Self::Error> {
        let rest = cursor.input.get(cursor.offset..).unwrap_or("");
        let Some(after_brace) = rest.strip_prefix('{') else {
            return Err(ReplayScriptError::InvalidStringEscape {
                escape: 'u',
                offset: escape_offset,
            });
        };
        let Some((hex, _)) = after_brace.split_once('}') else {
            return Err(ReplayScriptError::UnexpectedEof {
                expected: "closing '}' in unicode escape",
            });
        };
        let code =
            u32::from_str_radix(hex, 16).map_err(|_| ReplayScriptError::InvalidStringEscape {
                escape: 'u',
                offset: escape_offset,
            })?;
        let decoded = char::from_u32(code).ok_or(ReplayScriptError::InvalidStringEscape {
            escape: 'u',
            offset: escape_offset,
        })?;
        cursor.offset += 1 + hex.len() + 1;
        Ok(Self(decoded))
    }
}

struct RonDecodedString(String);

impl TryFrom<&mut RonCursor<'_>> for RonDecodedString {
    type Error = ReplayScriptError;

    fn try_from(cursor: &mut RonCursor<'_>) -> Result<Self, Self::Error> {
        let _ = RonPunct::try_from((&mut *cursor, '"', "string literal"))?;
        let mut out = String::new();
        loop {
            let rest = cursor.input.get(cursor.offset..).unwrap_or("");
            let Some(ch) = rest.chars().next() else {
                return Err(ReplayScriptError::UnexpectedEof {
                    expected: "closing '\"'",
                });
            };
            cursor.offset += ch.len_utf8();
            if ch == '"' {
                return Ok(Self(out));
            }
            if ch != '\\' {
                out.push(ch);
                continue;
            }
            let escape_offset = cursor.offset;
            let esc_rest = cursor.input.get(escape_offset..).unwrap_or("");
            let Some(esc) = esc_rest.chars().next() else {
                return Err(ReplayScriptError::UnexpectedEof {
                    expected: "escape sequence",
                });
            };
            cursor.offset += esc.len_utf8();
            match esc {
                '\\' => out.push('\\'),
                '"' => out.push('"'),
                '\'' => out.push('\''),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                '0' => out.push('\0'),
                'u' => out.push(RonUnicodeEscape::try_from((&mut *cursor, escape_offset))?.0),
                other => {
                    return Err(ReplayScriptError::InvalidStringEscape {
                        escape: other,
                        offset: escape_offset,
                    });
                }
            }
        }
    }
}

struct RonStep<T>(TraceStep<T>);

impl<T> TryFrom<(&mut RonCursor<'_>, usize)> for RonStep<T>
where
    T: FromStr,
    T::Err: fmt::Display,
{
    type Error = ReplayScriptError;

    fn try_from((cursor, step_index): (&mut RonCursor<'_>, usize)) -> Result<Self, Self::Error> {
        let _ = RonWhitespace::from(&mut *cursor);
        if cursor
            .input
            .get(cursor.offset..)
            .and_then(|rest| rest.chars().next())
            .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
        {
            let _ = RonIdent::try_from((&mut *cursor, "step struct name"))?;
        }
        let _ = RonPunct::try_from((&mut *cursor, '(', "'('"))?;
        let mut tick: Option<u64> = None;
        let mut payload_raw: Option<String> = None;
        loop {
            let _ = RonWhitespace::from(&mut *cursor);
            if cursor
                .input
                .get(cursor.offset..)
                .is_some_and(|rest| rest.starts_with(')'))
            {
                cursor.offset += 1;
                break;
            }
            let field_offset = cursor.offset;
            let field = RonIdent::try_from((&mut *cursor, "step field name"))?.0;
            let _ = RonPunct::try_from((&mut *cursor, ':', "':'"))?;
            match field {
                "tick" => {
                    if tick.is_some() {
                        return Err(ReplayScriptError::DuplicateField {
                            container: "TraceStep",
                            field: "tick",
                        });
                    }
                    tick = Some(RonUint::try_from((&mut *cursor, "tick"))?.0);
                }
                "payload" => {
                    if payload_raw.is_some() {
                        return Err(ReplayScriptError::DuplicateField {
                            container: "TraceStep",
                            field: "payload",
                        });
                    }
                    payload_raw = Some(RonDecodedString::try_from(&mut *cursor)?.0);
                }
                other => {
                    return Err(ReplayScriptError::UnexpectedToken {
                        expected: "field `tick` or `payload`",
                        found: other.to_string(),
                        offset: field_offset,
                    });
                }
            }
            let _ = RonWhitespace::from(&mut *cursor);
            if cursor
                .input
                .get(cursor.offset..)
                .is_some_and(|rest| rest.starts_with(','))
            {
                cursor.offset += 1;
            } else {
                let _ = RonPunct::try_from((&mut *cursor, ')', "',' or ')'"))?;
                break;
            }
        }
        let tick = tick.ok_or(ReplayScriptError::MissingField {
            container: "TraceStep",
            field: "tick",
        })?;
        let payload_raw = payload_raw.ok_or(ReplayScriptError::MissingField {
            container: "TraceStep",
            field: "payload",
        })?;
        let payload =
            T::from_str(&payload_raw).map_err(|error| ReplayScriptError::InvalidPayload {
                step_index,
                tick,
                reason: error.to_string(),
            })?;
        Ok(Self(TraceStep { tick, payload }))
    }
}

struct RonStepList<T>(Vec<TraceStep<T>>);

impl<T> TryFrom<&mut RonCursor<'_>> for RonStepList<T>
where
    T: FromStr,
    T::Err: fmt::Display,
{
    type Error = ReplayScriptError;

    fn try_from(cursor: &mut RonCursor<'_>) -> Result<Self, Self::Error> {
        let _ = RonPunct::try_from((&mut *cursor, '[', "'['"))?;
        let mut steps = Vec::new();
        loop {
            let _ = RonWhitespace::from(&mut *cursor);
            if cursor
                .input
                .get(cursor.offset..)
                .is_some_and(|rest| rest.starts_with(']'))
            {
                cursor.offset += 1;
                return Ok(Self(steps));
            }
            let step = RonStep::<T>::try_from((&mut *cursor, steps.len()))?.0;
            steps.push(step);
            let _ = RonWhitespace::from(&mut *cursor);
            if cursor
                .input
                .get(cursor.offset..)
                .is_some_and(|rest| rest.starts_with(','))
            {
                cursor.offset += 1;
            } else {
                let _ = RonPunct::try_from((&mut *cursor, ']', "',' or ']'"))?;
                return Ok(Self(steps));
            }
        }
    }
}

impl<T> TryFrom<&str> for ReplayScript<T>
where
    T: FromStr,
    T::Err: fmt::Display,
{
    type Error = ReplayScriptError;

    fn try_from(input: &str) -> Result<Self, Self::Error> {
        let mut cursor = RonCursor { input, offset: 0 };
        let _ = RonWhitespace::from(&mut cursor);
        if cursor
            .input
            .get(cursor.offset..)
            .and_then(|rest| rest.chars().next())
            .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
        {
            let _ = RonIdent::try_from((&mut cursor, "ReplayScript"))?;
        }
        let _ = RonPunct::try_from((&mut cursor, '(', "'('"))?;
        let mut version: Option<u32> = None;
        let mut steps: Option<Vec<TraceStep<T>>> = None;
        loop {
            let _ = RonWhitespace::from(&mut cursor);
            if cursor
                .input
                .get(cursor.offset..)
                .is_some_and(|rest| rest.starts_with(')'))
            {
                cursor.offset += 1;
                break;
            }
            let field_offset = cursor.offset;
            let field = RonIdent::try_from((&mut cursor, "ReplayScript field name"))?.0;
            let _ = RonPunct::try_from((&mut cursor, ':', "':'"))?;
            match field {
                "version" => {
                    if version.is_some() {
                        return Err(ReplayScriptError::DuplicateField {
                            container: "ReplayScript",
                            field: "version",
                        });
                    }
                    let raw = RonUint::try_from((&mut cursor, "version"))?.0;
                    let parsed =
                        u32::try_from(raw).map_err(|_| ReplayScriptError::InvalidInteger {
                            field: "version",
                            raw: raw.to_string(),
                        })?;
                    version = Some(parsed);
                }
                "steps" => {
                    if steps.is_some() {
                        return Err(ReplayScriptError::DuplicateField {
                            container: "ReplayScript",
                            field: "steps",
                        });
                    }
                    steps = Some(RonStepList::<T>::try_from(&mut cursor)?.0);
                }
                other => {
                    return Err(ReplayScriptError::UnexpectedToken {
                        expected: "field `version` or `steps`",
                        found: other.to_string(),
                        offset: field_offset,
                    });
                }
            }
            let _ = RonWhitespace::from(&mut cursor);
            if cursor
                .input
                .get(cursor.offset..)
                .is_some_and(|rest| rest.starts_with(','))
            {
                cursor.offset += 1;
            } else {
                let _ = RonPunct::try_from((&mut cursor, ')', "',' or ')'"))?;
                break;
            }
        }
        let _ = RonWhitespace::from(&mut cursor);
        if let Some(ch) = cursor
            .input
            .get(cursor.offset..)
            .and_then(|rest| rest.chars().next())
        {
            return Err(ReplayScriptError::UnexpectedToken {
                expected: "end of input",
                found: ch.to_string(),
                offset: cursor.offset,
            });
        }
        let version = version.ok_or(ReplayScriptError::MissingField {
            container: "ReplayScript",
            field: "version",
        })?;
        if version != REPLAY_SCRIPT_VERSION {
            return Err(ReplayScriptError::UnsupportedVersion {
                expected: REPLAY_SCRIPT_VERSION,
                actual: version,
            });
        }
        let steps = steps.ok_or(ReplayScriptError::MissingField {
            container: "ReplayScript",
            field: "steps",
        })?;
        Ok(Self { version, steps })
    }
}

impl<T> TryFrom<&ReplayScriptRon> for ReplayScript<T>
where
    T: FromStr,
    T::Err: fmt::Display,
{
    type Error = ReplayScriptError;

    fn try_from(ron: &ReplayScriptRon) -> Result<Self, Self::Error> {
        Self::try_from(ron.0.as_str())
    }
}
