use std::time::Duration;

use vmux_tui::Theme;

use crate::tui_render::TerminalMode;
use crate::tui_render::builder::{BuilderStepState, BuilderTab, BuilderView};
use crate::tui_render::builder_feed::{BuildDiagnostic, BuildFeedSnapshot, DiagnosticLevel};

pub(super) fn build_left_pane(
    mode: TerminalMode,
    width: usize,
    height: usize,
    frame: usize,
    steps: &[(String, BuilderStepState, Option<Duration>)],
    feed: &BuildFeedSnapshot,
) -> Vec<String> {
    let theme = mode.theme();
    let mut rows = Vec::new();
    let done = steps
        .iter()
        .filter(|(_, st, _)| *st == BuilderStepState::Done)
        .count();
    let total = steps.len();

    rows.push(format!(
        " {} {}",
        theme.primary("PIPELINE"),
        theme.muted(&format!("{done}/{total}"))
    ));
    let bar_w = width.saturating_sub(2).clamp(8, 36);
    rows.push(format!(" {}", mode.gradient_bar(done, total, bar_w, frame)));
    rows.push(String::new());

    let step_budget = height.saturating_sub(9).clamp(3, 16);
    let active_idx = steps
        .iter()
        .position(|(_, st, _)| *st == BuilderStepState::Running)
        .unwrap_or_else(|| done.saturating_sub(1));
    let start = active_idx.saturating_sub(step_budget / 2);
    let end = (start + step_budget).min(steps.len());

    for (name, state, dur) in &steps[start..end] {
        let (glyph, styled_name) = match state {
            BuilderStepState::Done => (theme.green("✓"), theme.muted(name)),
            BuilderStepState::Running => (
                theme.primary(TerminalMode::spinner(frame)),
                theme.bold(name),
            ),
            BuilderStepState::Failed => (theme.red("✗"), theme.red(name)),
            BuilderStepState::Pending => (theme.muted("·"), theme.muted(name)),
        };
        let time_str = dur
            .map(|d| theme.muted(&TerminalMode::format_duration(d)))
            .unwrap_or_default();
        let line = if time_str.is_empty() {
            format!(" {glyph} {styled_name}")
        } else {
            format!(" {glyph} {styled_name} {time_str}")
        };
        if *state == BuilderStepState::Running {
            rows.push(theme.surface_row(&line, width));
        } else {
            rows.push(line);
        }
    }

    rows.push(String::new());
    rows.push(format!(
        " {} {}",
        theme.primary("CRATES"),
        theme.muted(&format!("{} built", feed.compiled_crates))
    ));
    if let Some(current) = &feed.current_crate {
        rows.push(format!(
            " {} {}",
            theme.primary(TerminalMode::spinner(frame)),
            theme.text(current)
        ));
    }
    for name in feed.recent_crates.iter().rev().take(6) {
        if feed.current_crate.as_deref() == Some(name.as_str()) {
            continue;
        }
        rows.push(format!(" {} {}", theme.green("·"), theme.muted(name)));
    }

    fit_pane(rows, width, height)
}

pub(super) fn build_right_pane(
    mode: TerminalMode,
    width: usize,
    height: usize,
    view: &BuilderView,
    steps: &[(String, BuilderStepState, Option<Duration>)],
    feed: &BuildFeedSnapshot,
) -> Vec<String> {
    let theme = mode.theme();
    let mut rows = Vec::new();
    rows.push(render_tabs(theme, view.tab, feed));
    rows.push(theme.muted(&"─".repeat(width)));

    let content_h = height.saturating_sub(2);
    let content = match view.tab {
        BuilderTab::Overview => build_overview(theme, content_h, steps, feed),
        BuilderTab::Diagnostics => build_diagnostics(theme, width, content_h, view, feed),
        BuilderTab::Logs => build_logs(theme, content_h, view, feed),
    };
    rows.extend(content);
    fit_pane(rows, width, height)
}

fn render_tabs(theme: Theme, active: BuilderTab, feed: &BuildFeedSnapshot) -> String {
    let diag_label = format!(
        "2 Diagnostics ({}E/{}W)",
        feed.error_count, feed.warning_count
    );
    let log_label = format!("3 Logs ({})", feed.logs.len());
    let tabs = [
        (BuilderTab::Overview, "1 Overview"),
        (BuilderTab::Diagnostics, diag_label.as_str()),
        (BuilderTab::Logs, log_label.as_str()),
    ];
    let mut bar = String::from(" ");
    for (tab, label) in tabs {
        if tab == active {
            bar.push_str(&theme.primary(&format!("[{label}]")));
        } else {
            bar.push_str(&theme.muted(&format!(" {label} ")));
        }
        bar.push(' ');
    }
    bar
}

fn build_overview(
    theme: Theme,
    height: usize,
    steps: &[(String, BuilderStepState, Option<Duration>)],
    feed: &BuildFeedSnapshot,
) -> Vec<String> {
    let mut rows = Vec::new();
    let active = steps
        .iter()
        .find(|(_, st, _)| *st == BuilderStepState::Running)
        .map(|(name, _, _)| name.as_str())
        .unwrap_or("Preparing build");
    rows.push(format!(
        " {} {}",
        theme.muted("Active:"),
        theme.bold(active)
    ));
    if let Some(holder) = &feed.lock_holder {
        rows.push(format!(" {} {}", theme.gold("Lock:"), theme.text(holder)));
    }
    if let Some(current) = &feed.current_crate {
        rows.push(format!(
            " {} {}",
            theme.muted("Crate:"),
            theme.text(current)
        ));
    }
    rows.push(String::new());

    if !feed.diagnostics.is_empty() {
        rows.push(format!(
            " {}",
            theme.primary(&format!(
                "RECENT DIAGNOSTICS ({}E / {}W)",
                feed.error_count, feed.warning_count
            ))
        ));
        for diag in feed.diagnostics.iter().rev().take(4) {
            rows.push(format_diag_row(theme, diag, false));
        }
        rows.push(String::new());
    }

    rows.push(format!(" {}", theme.primary("LIVE OUTPUT")));
    let remaining = height.saturating_sub(rows.len()).max(2);
    let start = feed.logs.len().saturating_sub(remaining);
    for line in &feed.logs[start..] {
        rows.push(format!(" {}", theme.muted(line)));
    }
    rows
}

fn build_diagnostics(
    theme: Theme,
    width: usize,
    height: usize,
    view: &BuilderView,
    feed: &BuildFeedSnapshot,
) -> Vec<String> {
    let filtered: Vec<&BuildDiagnostic> = feed
        .diagnostics
        .iter()
        .filter(|d| !view.errors_only || d.level == DiagnosticLevel::Error)
        .collect();
    if filtered.is_empty() {
        let msg = if view.errors_only {
            "No compiler errors captured."
        } else {
            "No compiler diagnostics captured yet."
        };
        return vec![format!(" {}", theme.muted(msg))];
    }

    let selected = view.selected_diag.min(filtered.len().saturating_sub(1));
    let list_h = (height / 2).clamp(3, 12);
    let start = selected.saturating_sub(list_h / 2);
    let end = (start + list_h).min(filtered.len());

    let mut rows = Vec::new();
    for (idx, diag) in filtered.iter().enumerate().take(end).skip(start) {
        let row = format_diag_row(theme, diag, idx == selected);
        if idx == selected {
            rows.push(theme.surface_row(&row, width));
        } else {
            rows.push(row);
        }
    }

    rows.push(theme.muted(&"─".repeat(width)));
    if let Some(diag) = filtered.get(selected) {
        for line in diag
            .rendered
            .lines()
            .take(height.saturating_sub(rows.len()))
        {
            rows.push(format!(" {}", theme.text(line)));
        }
    }
    rows
}

fn build_logs(
    theme: Theme,
    height: usize,
    view: &BuilderView,
    feed: &BuildFeedSnapshot,
) -> Vec<String> {
    if feed.logs.is_empty() {
        return vec![format!(" {}", theme.muted("Waiting for build output..."))];
    }
    let body_h = height.saturating_sub(1).max(1);
    let total = feed.logs.len();
    let max_scroll = total.saturating_sub(body_h);
    let start = if view.follow_logs {
        max_scroll
    } else {
        view.log_scroll.min(max_scroll)
    };
    let end = (start + body_h).min(total);
    let status = if view.follow_logs {
        theme.green("FOLLOW")
    } else {
        theme.gold("PAUSED")
    };
    let mut rows = Vec::with_capacity(height);
    rows.push(format!(
        " {} {}",
        status,
        theme.muted(&format!("lines {}-{end} / {total}", start + 1))
    ));
    for line in &feed.logs[start..end] {
        rows.push(format!(" {}", theme.text(line)));
    }
    rows
}

fn format_diag_row(theme: Theme, diag: &BuildDiagnostic, selected: bool) -> String {
    let badge = match diag.level {
        DiagnosticLevel::Error => theme.red("E"),
        DiagnosticLevel::Warning => theme.gold("W"),
    };
    let loc = diag
        .location
        .as_deref()
        .map(|l| format!(" {}", theme.muted(l)))
        .unwrap_or_default();
    let msg = if selected {
        theme.bold(&diag.message)
    } else {
        theme.text(&diag.message)
    };
    format!(" [{badge}] {}{loc} — {msg}", theme.muted(&diag.crate_name))
}

fn fit_pane(rows: Vec<String>, width: usize, height: usize) -> Vec<String> {
    let mut out = Vec::with_capacity(height);
    for idx in 0..height {
        let raw = rows.get(idx).map(String::as_str).unwrap_or("");
        let fitted = Theme::truncate_ellipsis(raw, width);
        let pad = width.saturating_sub(Theme::display_width(&fitted));
        out.push(format!("{fitted}{}", " ".repeat(pad)));
    }
    out
}
