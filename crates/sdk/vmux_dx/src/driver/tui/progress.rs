use std::collections::VecDeque;
use std::env;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex};

use serde_json::Value;

const MAX_RECENT_LOGS: usize = 500;

static QUIET: AtomicBool = AtomicBool::new(false);
static COMPILED: AtomicU32 = AtomicU32::new(0);
static DETAIL: LazyLock<Mutex<Option<String>>> = LazyLock::new(|| Mutex::new(None));
static LOCK_HOLDER: LazyLock<Mutex<Option<String>>> = LazyLock::new(|| Mutex::new(None));
static RECENT_LOGS: LazyLock<Mutex<VecDeque<String>>> =
    LazyLock::new(|| Mutex::new(VecDeque::with_capacity(MAX_RECENT_LOGS)));
static FAILURE_TAIL: LazyLock<Mutex<Vec<String>>> = LazyLock::new(|| Mutex::new(Vec::new()));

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

    pub(crate) fn clear_step() {
        COMPILED.store(0, Ordering::Release);
        if let Ok(mut guard) = DETAIL.lock() {
            *guard = None;
        }
    }

    pub(crate) fn clear() {
        Self::clear_step();
        if let Ok(mut logs) = RECENT_LOGS.lock() {
            logs.clear();
        }
        if let Ok(mut tail) = FAILURE_TAIL.lock() {
            tail.clear();
        }
    }

    pub(crate) fn set_failure_tail(lines: Vec<String>) {
        if let Ok(mut tail) = FAILURE_TAIL.lock() {
            *tail = lines;
        }
    }

    pub(crate) fn take_failure_tail() -> Vec<String> {
        FAILURE_TAIL
            .lock()
            .map(|mut tail| std::mem::take(&mut *tail))
            .unwrap_or_default()
    }

    pub(crate) fn current() -> Option<String> {
        DETAIL.lock().ok().and_then(|guard| guard.clone())
    }

    pub(crate) fn compiled_count() -> u32 {
        COMPILED.load(Ordering::Acquire)
    }

    pub(crate) fn recent_logs() -> Vec<String> {
        RECENT_LOGS
            .lock()
            .map(|logs| logs.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub(crate) fn push_recent_log(raw: &str) {
        let cleaned = Self::strip_ansi(raw);
        let trimmed = cleaned.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Ok(mut logs) = RECENT_LOGS.lock() {
            if logs.back().map(String::as_str) == Some(trimmed) {
                return;
            }
            if logs.len() >= MAX_RECENT_LOGS {
                logs.pop_front();
            }
            logs.push_back(trimmed.to_owned());
        }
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
        if let Some(parsed) = Self::observe_cargo_json(raw.trim()) {
            return parsed;
        }
        Self::push_recent_log(raw);
        if let Some(summary) = Self::extract_status(raw) {
            let inc = u32::from(summary.starts_with("Compiling "));
            COMPILED.fetch_add(inc, Ordering::AcqRel);
            let _ = DETAIL.lock().map(|mut guard| *guard = Some(summary));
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
                    let line = format!("Compiled {name}");
                    Self::push_recent_log(&line);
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
                if let Some(first) = rendered.as_deref().and_then(|t| t.lines().next()) {
                    Self::push_recent_log(first);
                }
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
                    Some((idx, _)) => short.get(..idx).unwrap_or(short),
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
