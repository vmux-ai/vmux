use std::env;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};

use crate::tui_render::builder_feed::{self, BuildFeedSnapshot};

static QUIET: AtomicBool = AtomicBool::new(false);
static BUILDER_TUI: AtomicBool = AtomicBool::new(false);
static DETAIL: LazyLock<Mutex<Option<String>>> = LazyLock::new(|| Mutex::new(None));

pub(crate) struct LiveProgress;

impl LiveProgress {
    pub(crate) fn set_quiet(enabled: bool) {
        let verbose = env::var_os("VMUX_VERBOSE")
            .is_some_and(|v| !v.is_empty() && v != "0" && !v.eq_ignore_ascii_case("false"));
        QUIET.store(enabled && !verbose, Ordering::Release);
    }

    pub(crate) fn is_quiet() -> bool {
        QUIET.load(Ordering::Acquire) || BUILDER_TUI.load(Ordering::Acquire)
    }

    pub(crate) fn set_builder_tui(enabled: bool) {
        BUILDER_TUI.store(enabled, Ordering::Release);
    }

    pub(crate) fn is_builder_tui() -> bool {
        BUILDER_TUI.load(Ordering::Acquire)
    }

    pub(crate) fn reset_feed() {
        builder_feed::reset();
        Self::clear();
    }

    pub(crate) fn set_lock_holder(holder: Option<String>) {
        builder_feed::set_lock_holder(holder);
    }

    pub(crate) fn lock_holder() -> Option<String> {
        builder_feed::lock_holder()
    }

    pub(crate) fn push_log(line: &str) {
        builder_feed::push_log(&Self::strip_ansi(line));
    }

    pub(crate) fn snapshot() -> BuildFeedSnapshot {
        builder_feed::snapshot()
    }

    pub(crate) fn clear() {
        if let Ok(mut guard) = DETAIL.lock() {
            *guard = None;
        }
    }

    pub(crate) fn current() -> Option<String> {
        DETAIL.lock().ok().and_then(|guard| guard.clone())
    }

    pub(crate) fn observe_line(raw: &str) {
        let cleaned = Self::strip_ansi(raw);
        let trimmed = cleaned.trim();
        if let Some(json_summary) = builder_feed::observe_json(trimmed) {
            if !json_summary.is_empty()
                && let Ok(mut guard) = DETAIL.lock()
            {
                *guard = Some(json_summary);
            }
            return;
        }
        let status = Self::extract_status(&cleaned);
        builder_feed::observe_plain(&cleaned, status.as_deref());
        if let Some(summary) = status
            && let Ok(mut guard) = DETAIL.lock()
        {
            *guard = Some(summary);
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
