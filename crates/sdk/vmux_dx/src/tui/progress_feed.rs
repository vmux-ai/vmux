use std::collections::VecDeque;
use std::mem;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex};

use serde_json::Value;

use crate::environment::Environment;

const MAX_RECENT_LOGS: usize = 500;

static FEED: LazyLock<ProgressFeed> = LazyLock::new(ProgressFeed::default);

pub(crate) struct ProgressFeed {
    quiet: AtomicBool,
    verbose: AtomicBool,
    compiled: AtomicU32,
    detail: Mutex<Option<String>>,
    lock_holder: Mutex<Option<String>>,
    recent_logs: Mutex<VecDeque<String>>,
    failure_tail: Mutex<Vec<String>>,
}

impl Default for ProgressFeed {
    fn default() -> Self {
        let verbose = Environment::current()
            .get("VMUX_VERBOSE")
            .is_some_and(|v| !v.is_empty() && v != "0" && !v.eq_ignore_ascii_case("false"));
        Self {
            quiet: AtomicBool::new(false),
            verbose: AtomicBool::new(verbose),
            compiled: AtomicU32::new(0),
            detail: Mutex::new(None),
            lock_holder: Mutex::new(None),
            recent_logs: Mutex::new(VecDeque::with_capacity(MAX_RECENT_LOGS)),
            failure_tail: Mutex::new(Vec::new()),
        }
    }
}

impl From<&ProgressFeed> for u32 {
    fn from(feed: &ProgressFeed) -> Self {
        feed.compiled.load(Ordering::Acquire)
    }
}

impl From<&ProgressFeed> for Vec<String> {
    fn from(feed: &ProgressFeed) -> Self {
        feed.recent_logs
            .lock()
            .map(|logs| logs.iter().cloned().collect())
            .unwrap_or_default()
    }
}

impl ProgressFeed {
    pub(crate) fn global() -> &'static Self {
        &FEED
    }

    pub(crate) fn set_verbose(&self, enabled: bool) {
        self.verbose.store(enabled, Ordering::Release);
    }

    pub(crate) fn set_quiet(&self, enabled: bool) {
        let verbose = self.verbose.load(Ordering::Acquire);
        self.quiet.store(enabled && !verbose, Ordering::Release);
    }

    pub(crate) fn is_quiet(&self) -> bool {
        self.quiet.load(Ordering::Acquire)
    }

    pub(crate) fn clear_step(&self) {
        self.compiled.store(0, Ordering::Release);
        if let Ok(mut guard) = self.detail.lock() {
            *guard = None;
        }
    }

    pub(crate) fn clear(&self) {
        self.clear_step();
        if let Ok(mut logs) = self.recent_logs.lock() {
            logs.clear();
        }
        if let Ok(mut tail) = self.failure_tail.lock() {
            tail.clear();
        }
    }

    pub(crate) fn take_failure_tail(&self) -> Vec<String> {
        self.failure_tail
            .lock()
            .map(|mut tail| mem::take(&mut *tail))
            .unwrap_or_default()
    }

    pub(crate) fn push_recent_log(&self, raw: &str) {
        let cleaned = String::from(AnsiText(raw));
        let trimmed = cleaned.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Ok(mut logs) = self.recent_logs.lock() {
            if logs.back().map(String::as_str) == Some(trimmed) {
                return;
            }
            if logs.len() >= MAX_RECENT_LOGS {
                logs.pop_front();
            }
            logs.push_back(trimmed.to_owned());
        }
    }
}

pub(crate) struct CurrentDetail(pub(crate) Option<String>);

impl From<&ProgressFeed> for CurrentDetail {
    fn from(feed: &ProgressFeed) -> Self {
        Self(feed.detail.lock().ok().and_then(|guard| guard.clone()))
    }
}

pub(crate) struct LockHolder(pub(crate) Option<String>);

impl From<&ProgressFeed> for LockHolder {
    fn from(feed: &ProgressFeed) -> Self {
        Self(feed.lock_holder.lock().ok().and_then(|guard| guard.clone()))
    }
}

pub(crate) struct LockHolderSet;

impl From<(&ProgressFeed, Option<String>)> for LockHolderSet {
    fn from((feed, holder): (&ProgressFeed, Option<String>)) -> Self {
        if let Ok(mut guard) = feed.lock_holder.lock() {
            *guard = holder;
        }
        Self
    }
}

pub(crate) struct FailureTailSet;

impl From<(&ProgressFeed, Vec<String>)> for FailureTailSet {
    fn from((feed, lines): (&ProgressFeed, Vec<String>)) -> Self {
        if let Ok(mut tail) = feed.failure_tail.lock() {
            *tail = lines;
        }
        Self
    }
}

pub(crate) struct CargoLineObserver<'a>(pub(crate) &'a ProgressFeed, pub(crate) &'a str);

impl From<CargoLineObserver<'_>> for Option<String> {
    fn from(CargoLineObserver(feed, raw): CargoLineObserver<'_>) -> Self {
        if let Ok(value) = serde_json::from_str::<Value>(raw.trim())
            && let Some(reason) = value.get("reason").and_then(Value::as_str)
        {
            match reason {
                "compiler-artifact" => {
                    let name = value
                        .get("target")
                        .and_then(|t| t.get("name"))
                        .and_then(Value::as_str)
                        .unwrap_or("crate");
                    let fresh = value.get("fresh").and_then(Value::as_bool).unwrap_or(false);
                    if !fresh {
                        let count = feed.compiled.fetch_add(1, Ordering::AcqRel) + 1;
                        let line = format!("Compiled {name}");
                        feed.push_recent_log(&line);
                        if let Ok(mut guard) = feed.detail.lock() {
                            *guard = Some(format!("Compiling {name} ({count} built)"));
                        }
                    }
                    return None;
                }
                "build-script-executed" | "build-finished" => return None,
                "compiler-message" => {
                    let rendered = value
                        .get("message")
                        .and_then(|m| m.get("rendered"))
                        .and_then(Value::as_str)
                        .map(|text| text.trim_end_matches(['\r', '\n']).to_owned());
                    if let Some(first) = rendered.as_deref().and_then(|t| t.lines().next()) {
                        feed.push_recent_log(first);
                    }
                    return rendered.filter(|text| !text.is_empty());
                }
                _ => {}
            }
        }
        feed.push_recent_log(raw);
        if let Some(summary) = Option::<String>::from(AnsiText(raw)) {
            let inc = u32::from(summary.starts_with("Compiling "));
            feed.compiled.fetch_add(inc, Ordering::AcqRel);
            let _ = feed.detail.lock().map(|mut guard| *guard = Some(summary));
        }
        Some(raw.to_owned())
    }
}

pub(super) struct AnsiText<'a>(pub(super) &'a str);

impl From<AnsiText<'_>> for Option<String> {
    fn from(ansi: AnsiText<'_>) -> Self {
        let cleaned = String::from(ansi);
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
}

impl From<AnsiText<'_>> for String {
    fn from(ansi: AnsiText<'_>) -> Self {
        let mut out = Self::with_capacity(ansi.0.len());
        let mut chars = ansi.0.chars().peekable();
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
