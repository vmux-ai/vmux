use std::collections::VecDeque;
use std::sync::{LazyLock, Mutex};

use bevy_ecs::prelude::Component;
use serde_json::Value;

const MAX_RECENT_CRATES: usize = 24;
const MAX_DIAGNOSTICS: usize = 256;
const MAX_LOGS: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DiagnosticLevel {
    Error,
    Warning,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BuildDiagnostic {
    pub(crate) level: DiagnosticLevel,
    pub(crate) crate_name: String,
    pub(crate) location: Option<String>,
    pub(crate) message: String,
    pub(crate) rendered: String,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BuildFeedSnapshot {
    pub(crate) compiled_crates: u32,
    pub(crate) current_crate: Option<String>,
    pub(crate) recent_crates: Vec<String>,
    pub(crate) lock_holder: Option<String>,
    pub(crate) diagnostics: Vec<BuildDiagnostic>,
    pub(crate) error_count: usize,
    pub(crate) warning_count: usize,
    pub(crate) logs: Vec<String>,
    pub(crate) revision: u64,
}

#[derive(Default)]
#[allow(unknown_lints, vmux_ecs_ownership)]
struct BuildFeed {
    compiled_crates: u32,
    current_crate: Option<String>,
    recent_crates: VecDeque<String>,
    lock_holder: Option<String>,
    diagnostics: VecDeque<BuildDiagnostic>,
    error_count: usize,
    warning_count: usize,
    logs: VecDeque<String>,
    revision: u64,
}

static FEED: LazyLock<Mutex<BuildFeed>> = LazyLock::new(|| Mutex::new(BuildFeed::default()));

pub(crate) fn reset() {
    if let Ok(mut feed) = FEED.lock() {
        *feed = BuildFeed::default();
    }
}

pub(crate) fn set_lock_holder(holder: Option<String>) {
    if let Ok(mut feed) = FEED.lock()
        && feed.lock_holder != holder
    {
        feed.lock_holder = holder;
        feed.revision = feed.revision.wrapping_add(1);
    }
}

pub(crate) fn lock_holder() -> Option<String> {
    FEED.lock().ok().and_then(|feed| feed.lock_holder.clone())
}

pub(crate) fn snapshot() -> BuildFeedSnapshot {
    let Ok(feed) = FEED.lock() else {
        return BuildFeedSnapshot::default();
    };
    BuildFeedSnapshot {
        compiled_crates: feed.compiled_crates,
        current_crate: feed.current_crate.clone(),
        recent_crates: feed.recent_crates.iter().cloned().collect(),
        lock_holder: feed.lock_holder.clone(),
        diagnostics: feed.diagnostics.iter().cloned().collect(),
        error_count: feed.error_count,
        warning_count: feed.warning_count,
        logs: feed.logs.iter().cloned().collect(),
        revision: feed.revision,
    }
}

pub(crate) fn push_log(cleaned: &str) {
    if cleaned.is_empty() {
        return;
    }
    if let Ok(mut feed) = FEED.lock() {
        append_log(&mut feed, cleaned.to_string());
        feed.revision = feed.revision.wrapping_add(1);
    }
}

pub(crate) fn observe_json(trimmed: &str) -> Option<String> {
    if !trimmed.starts_with('{') {
        return None;
    }
    let value: Value = serde_json::from_str(trimmed).ok()?;
    let reason = value.get("reason")?.as_str()?;
    let mut feed = FEED.lock().ok()?;
    match reason {
        "compiler-artifact" => Some(observe_artifact(&mut feed, &value)),
        "build-script-executed" => Some(observe_build_script(&mut feed, &value)),
        "compiler-message" => observe_message(&mut feed, &value),
        "build-finished" => Some(observe_finished(&mut feed, &value)),
        _ => Some(String::new()),
    }
}

fn observe_artifact(feed: &mut BuildFeed, value: &Value) -> String {
    let name = value
        .get("target")
        .and_then(|t| t.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("crate");
    let fresh = value.get("fresh").and_then(Value::as_bool).unwrap_or(false);
    if !fresh {
        feed.compiled_crates = feed.compiled_crates.saturating_add(1);
        record_crate(feed, name);
        let line = format!("Compiled {name}");
        append_log(feed, line.clone());
        feed.current_crate = Some(name.to_string());
        feed.revision = feed.revision.wrapping_add(1);
        return line;
    }
    feed.revision = feed.revision.wrapping_add(1);
    format!("Fresh {name}")
}

fn observe_build_script(feed: &mut BuildFeed, value: &Value) -> String {
    let pkg = value
        .get("package_id")
        .and_then(Value::as_str)
        .and_then(|id| id.split('#').next_back())
        .unwrap_or("build-script");
    let line = format!("Build script {pkg}");
    append_log(feed, line.clone());
    feed.revision = feed.revision.wrapping_add(1);
    line
}

fn observe_message(feed: &mut BuildFeed, value: &Value) -> Option<String> {
    let crate_name = value
        .get("target")
        .and_then(|t| t.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("rustc")
        .to_string();
    let msg = value.get("message")?;
    let level_str = msg.get("level").and_then(Value::as_str).unwrap_or("");
    let level = match level_str {
        "error" => DiagnosticLevel::Error,
        "warning" => DiagnosticLevel::Warning,
        _ => return Some(String::new()),
    };
    let text = msg
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let rendered = msg
        .get("rendered")
        .and_then(Value::as_str)
        .unwrap_or(&text)
        .to_string();
    let location = msg
        .get("spans")
        .and_then(Value::as_array)
        .and_then(|spans| {
            spans
                .iter()
                .find(|s| {
                    s.get("is_primary")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                })
                .or_else(|| spans.first())
        })
        .and_then(|span| {
            let file = span.get("file_name").and_then(Value::as_str)?;
            let line = span.get("line_start").and_then(Value::as_u64)?;
            Some(format!("{file}:{line}"))
        });
    push_diagnostic(
        feed,
        BuildDiagnostic {
            level,
            crate_name: crate_name.clone(),
            location,
            message: text.clone(),
            rendered: rendered.clone(),
        },
    );
    for rendered_line in rendered.lines() {
        append_log(feed, rendered_line.to_string());
    }
    feed.revision = feed.revision.wrapping_add(1);
    Some(format!("{level_str} in {crate_name}: {text}"))
}

fn observe_finished(feed: &mut BuildFeed, value: &Value) -> String {
    let success = value
        .get("success")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let line = if success {
        "Cargo build finished".to_string()
    } else {
        "Cargo build failed".to_string()
    };
    append_log(feed, line.clone());
    feed.revision = feed.revision.wrapping_add(1);
    line
}

pub(crate) fn observe_plain(cleaned: &str, status: Option<&str>) {
    let Ok(mut feed) = FEED.lock() else {
        return;
    };
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return;
    }
    append_log(&mut feed, trimmed.to_string());
    if let Some(summary) = status
        && let Some(crate_part) = summary
            .strip_prefix("Compiling ")
            .or_else(|| summary.strip_prefix("Checking "))
    {
        let name = crate_part.split_whitespace().next().unwrap_or(crate_part);
        feed.current_crate = Some(name.to_string());
        record_crate(&mut feed, name);
    }
    if trimmed.starts_with("error[") || trimmed.starts_with("error:") {
        let crate_name = feed
            .current_crate
            .clone()
            .unwrap_or_else(|| "build".to_string());
        push_diagnostic(
            &mut feed,
            BuildDiagnostic {
                level: DiagnosticLevel::Error,
                crate_name,
                location: None,
                message: trimmed.to_string(),
                rendered: trimmed.to_string(),
            },
        );
    } else if trimmed.starts_with("warning:") && !trimmed.contains("generated ") {
        let crate_name = feed
            .current_crate
            .clone()
            .unwrap_or_else(|| "build".to_string());
        push_diagnostic(
            &mut feed,
            BuildDiagnostic {
                level: DiagnosticLevel::Warning,
                crate_name,
                location: None,
                message: trimmed.to_string(),
                rendered: trimmed.to_string(),
            },
        );
    }
    feed.revision = feed.revision.wrapping_add(1);
}

fn record_crate(feed: &mut BuildFeed, name: &str) {
    if feed.recent_crates.back().map(String::as_str) == Some(name) {
        return;
    }
    if feed.recent_crates.len() >= MAX_RECENT_CRATES {
        feed.recent_crates.pop_front();
    }
    feed.recent_crates.push_back(name.to_string());
}

fn push_diagnostic(feed: &mut BuildFeed, diag: BuildDiagnostic) {
    match diag.level {
        DiagnosticLevel::Error => feed.error_count = feed.error_count.saturating_add(1),
        DiagnosticLevel::Warning => feed.warning_count = feed.warning_count.saturating_add(1),
    }
    if feed.diagnostics.len() >= MAX_DIAGNOSTICS {
        feed.diagnostics.pop_front();
    }
    feed.diagnostics.push_back(diag);
}

fn append_log(feed: &mut BuildFeed, line: String) {
    if feed.logs.len() >= MAX_LOGS {
        feed.logs.pop_front();
    }
    feed.logs.push_back(line);
}
