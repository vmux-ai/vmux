use std::fmt::{self, Write as _};

use super::{REPLAY_SCRIPT_VERSION, ReplayScript, ReplayScriptError, ReplayScriptRon};

struct RonEscapedString(String);

impl From<&str> for RonEscapedString {
    fn from(raw: &str) -> Self {
        let mut out = String::with_capacity(raw.len() + 2);
        out.push('"');
        for ch in raw.chars() {
            match ch {
                '\\' => out.push_str("\\\\"),
                '"' => out.push_str("\\\""),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                '\0' => out.push_str("\\0"),
                other if other.is_control() => {
                    let _ = write!(out, "\\u{{{:x}}}", other as u32);
                }
                other => out.push(other),
            }
        }
        out.push('"');
        Self(out)
    }
}

impl<T: fmt::Display> TryFrom<&ReplayScript<T>> for ReplayScriptRon {
    type Error = ReplayScriptError;

    fn try_from(script: &ReplayScript<T>) -> Result<Self, Self::Error> {
        if script.version != REPLAY_SCRIPT_VERSION {
            return Err(ReplayScriptError::UnsupportedVersion {
                expected: REPLAY_SCRIPT_VERSION,
                actual: script.version,
            });
        }
        let mut out = String::new();
        let _ = writeln!(out, "(");
        let _ = writeln!(out, "    version: {},", script.version);
        if script.steps.is_empty() {
            let _ = writeln!(out, "    steps: [],");
        } else {
            let _ = writeln!(out, "    steps: [");
            for step in &script.steps {
                let raw_payload = step.payload.to_string();
                let escaped = RonEscapedString::from(raw_payload.as_str()).0;
                let _ = writeln!(out, "        (");
                let _ = writeln!(out, "            tick: {},", step.tick);
                let _ = writeln!(out, "            payload: {escaped},");
                let _ = writeln!(out, "        ),");
            }
            let _ = writeln!(out, "    ],");
        }
        let _ = writeln!(out, ")");
        Ok(Self(out))
    }
}
