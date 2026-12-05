use std::env;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex};

use serde_json::Value;

static QUIET: AtomicBool = AtomicBool::new(false);
static COMPILED: AtomicU32 = AtomicU32::new(0);
static DETAIL: LazyLock<Mutex<Option<String>>> = LazyLock::new(|| Mutex::new(None));
static LOCK_HOLDER: LazyLock<Mutex<Option<String>>> = LazyLock::new(|| Mutex::new(None));

pub(crate) struct LiveProgress;

impl LiveProgress {
    pub(crate) fn set_quiet(enabled: bool) {
        let verbose = env::var_os("VMUX_VERBOSE")
            .is_some_and(|v| !v.is_empty() && v != "0" && !v.eq_ignore_ascii_case("false"));
        QUIET.store(enabled && !verbose, Ordering::Release);
    }

    pub(crate) fn is_quiet() -> bool {
        QUIET.load(Ordering::Acquire)
    }

    pub(crate) fn clear() {
        COMPILED.store(0, Ordering::Release);
        if let Ok(mut guard) = DETAIL.lock() {
            *guard = None;
        }
    }

    pub(crate) fn current() -> Option<String> {
        DETAIL.lock().ok().and_then(|guard| guard.clone())
    }

    pub(crate) fn set_lock_holder(holder: Option<String>) {
        if let Ok(mut guard) = LOCK_HOLDER.lock() {
            *guard = holder;
        }
    }

    pub(crate) fn lock_holder() -> Option<String> {
        LOCK_HOLDER.lock().ok().and_then(|guard| guard.clone())
    }

    pub(crate) fn observe_line(raw: &str) -> Option<String> {
        let trimmed = raw.trim();
        if trimmed.starts_with('{')
            && let Some(parsed) = Self::observe_cargo_json(trimmed)
        {
            return parsed;
        }
        if let Some(summary) = Self::extract_status(raw)
            && let Ok(mut guard) = DETAIL.lock()
        {
            *guard = Some(summary);
        }
        Some(raw.to_owned())
    }

    fn observe_cargo_json(trimmed: &str) -> Option<Option<String>> {
        let value: Value = serde_json::from_str(trimmed).ok()?;
        let reason = value.get("reason")?.as_str()?;
        match reason {
            "compiler-artifact" => {
                let name = value
                    .get("target")
                    .and_then(|t| t.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("crate");
                let fresh = value.get("fresh").and_then(Value::as_bool).unwrap_or(false);
                if !fresh {
                    let count = COMPILED.fetch_add(1, Ordering::AcqRel) + 1;
                    if let Ok(mut guard) = DETAIL.lock() {
                        *guard = Some(format!("Compiling {name} ({count} built)"));
                    }
                }
                Some(None)
            }
            "build-script-executed" => Some(None),
            "compiler-message" => {
                let rendered = value
                    .get("message")
                    .and_then(|m| m.get("rendered"))
                    .and_then(Value::as_str)
                    .map(|text| text.trim_end_matches(['\r', '\n']).to_owned());
                Some(rendered.filter(|text| !text.is_empty()))
            }
            "build-finished" => Some(None),
            _ => None,
        }
    }

    pub(super) fn extract_status(raw: &str) -> Option<String> {
        let cleaned = Self::strip_ansi(raw);
        let trimmed = cleaned.trim();
        if trimmed.is_empty() {
            return None;
        }
        const PREFIXES: &[&str] = &[
            "Compiling ",
            "Checking ",
            "Finished ",
            "Downloading ",
            "Downloaded ",
            "Updating ",
            "Locking ",
            "Building ",
            "Bundling ",
            "Packaging ",
            "Signing ",
            "Linking ",
            "Fetching ",
            "Resolving ",
            "Installing ",
            "Fresh ",
            "Blocking ",
        ];
        for prefix in PREFIXES {
            if let Some(rest) = trimmed.strip_prefix(prefix) {
                let short = rest.split(" (").next().unwrap_or(rest).trim();
                let compact = match short.char_indices().nth(42) {
                    Some((idx, _)) => &short[..idx],
                    None => short,
                };
                return Some(format!("{prefix}{compact}"));
            }
        }
        None
    }

    fn strip_ansi(input: &str) -> String {
        let mut out = String::with_capacity(input.len());
        let mut chars = input.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\x1b' && chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if ('\x40'..='\x7e').contains(&next) {
                        break;
                    }
                }
                continue;
            }
            out.push(ch);
        }
        out
    }
}
