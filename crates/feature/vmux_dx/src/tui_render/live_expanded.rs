use std::time::Duration;

use vmux_tui::Theme;

use super::TerminalMode;
use super::panes::join_columns;
use super::progress::{LiveStepRow, LiveStepState};

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_expanded_box(
    mode: TerminalMode,
    cols: u16,
    rows: u16,
    frame: usize,
    command: &str,
    branch: Option<&str>,
    profile: Option<&str>,
    free_bytes: Option<u64>,
    session_elapsed: Duration,
    completed: usize,
    total: usize,
    compiled_crates: u32,
    active_banner: Option<(&str, Option<&str>, Duration)>,
    steps: &[LiveStepRow],
    logs: &[String],
    log_scroll: usize,
    follow_logs: bool,
) -> String {
    let width = usize::from(cols).max(52);
    let height = usize::from(rows).max(14);
    let body_h = height.saturating_sub(1);
    let usable = width.saturating_sub(2);
    let composed = if usable >= 80 {
        let side_w = ((usable * 34) / 100).clamp(30, 44);
        let main_w = usable.saturating_sub(side_w + 1);
        let side = build_sidebar(
            mode,
            side_w,
            body_h,
            frame,
            command,
            branch,
            profile,
            free_bytes,
            session_elapsed,
            completed,
            total,
            compiled_crates,
            steps,
        );
        let main = build_main_pane(
            mode,
            main_w,
            body_h,
            command,
            branch,
            session_elapsed,
            active_banner,
            steps,
            logs,
            log_scroll,
            follow_logs,
        );
        join_columns(&[side, main])
    } else {
        build_stacked(
            mode,
            usable,
            body_h,
            frame,
            command,
            branch,
            completed,
            total,
            active_banner,
            steps,
            logs,
            log_scroll,
            follow_logs,
        )
    };
    let mut out = String::new();
    for line in composed.into_iter().take(body_h) {
        out.push(' ');
        out.push_str(&Theme::truncate_ellipsis(&line, usable));
        out.push('\n');
    }
    out.push(' ');
    out.push_str(&expanded_footer(mode, usable, follow_logs));
    out
}

#[allow(clippy::too_many_arguments)]
fn build_sidebar(
    mode: TerminalMode,
    width: usize,
    height: usize,
    frame: usize,
    command: &str,
    branch: Option<&str>,
    profile: Option<&str>,
    free_bytes: Option<u64>,
    session_elapsed: Duration,
    completed: usize,
    total: usize,
    compiled_crates: u32,
    steps: &[LiveStepRow],
) -> Vec<String> {
    let theme = mode.theme();
    let inner = width.saturating_sub(1);
    let sep = theme.muted("│");
    let mut rows = Vec::new();
    let dots = format!(
        "{} {} {}",
        theme.muted("●"),
        theme.muted("●"),
        theme.muted("●")
    );
    rows.push(format!("{dots}  {}", theme.muted("vmux")));
    rows.push(String::new());
    let branch_label = branch.unwrap_or("current");
    let card_top = format!(" {} {}", theme.primary("●"), theme.bold(branch_label));
    rows.push(theme.surface_row(&card_top, inner));
    let mut meta = format!("{command} · {}", profile.unwrap_or("dev"));
    if let Some(free) = free_bytes {
        meta.push_str(&format!(" · {:.0} GiB", TerminalMode::gib(free)));
    }
    rows.push(format!("   {}", theme.muted(&meta)));
    rows.push(String::new());
    rows.push(format!(" {}", theme.muted("PROGRESS")));
    let bar_w = inner.saturating_sub(4).clamp(12, 24);
    let bar = mode.gradient_bar(completed, total, bar_w, frame);
    rows.push(format!(" {bar}"));
    let pct = (completed * 100).checked_div(total).unwrap_or(0);
    let mut stats = format!(" {pct:>3}% · {completed}/{total}");
    if compiled_crates > 0 {
        stats.push_str(&format!(" · {compiled_crates} crates"));
    }
    stats.push_str(&format!(
        " · {}",
        TerminalMode::format_duration(session_elapsed)
    ));
    rows.push(theme.muted(&stats));
    rows.push(String::new());
    rows.push(format!(
        " {} {}",
        theme.primary("PIPELINE"),
        theme.muted(&format!("{completed}/{total}"))
    ));
    let max_steps = height.saturating_sub(rows.len()).max(1);
    push_pipeline_steps(&mut rows, theme, frame, inner, steps, max_steps);
    let mut out = Vec::with_capacity(height);
    for index in 0..height {
        let raw = rows.get(index).map(String::as_str).unwrap_or("");
        let fitted = Theme::truncate_ellipsis(raw, inner);
        let pad = inner.saturating_sub(Theme::display_width(&fitted));
        out.push(format!("{fitted}{}{sep}", " ".repeat(pad)));
    }
    out
}

fn push_pipeline_steps(
    rows: &mut Vec<String>,
    theme: Theme,
    frame: usize,
    inner: usize,
    steps: &[LiveStepRow],
    max_steps: usize,
) {
    if steps.is_empty() {
        return;
    }
    let spaced = steps.len().saturating_mul(2).saturating_sub(1) <= max_steps;
    let visible = if spaced { steps.len() } else { max_steps };
    let active_idx = steps
        .iter()
        .position(|(_, st, _, _)| *st == LiveStepState::Running)
        .unwrap_or(0);
    let start = if steps.len() > visible {
        active_idx
            .saturating_sub(visible / 2)
            .min(steps.len() - visible)
    } else {
        0
    };
    let end = (start + visible).min(steps.len());
    for (offset, (name, state, dur, _)) in steps[start..end].iter().enumerate() {
        let step_num = start + offset + 1;
        let last = step_num == steps.len();
        let (glyph, label) = match state {
            LiveStepState::Done => (theme.green("✓"), theme.muted(name)),
            LiveStepState::Running => (
                theme.primary(TerminalMode::spinner(frame)),
                theme.bold(name),
            ),
            LiveStepState::Failed => (theme.red("✗"), theme.red(name)),
            LiveStepState::Pending => (theme.muted("○"), theme.muted(name)),
        };
        let rail = if spaced {
            String::new()
        } else {
            let connector = if step_num == 1 && !last {
                "┌"
            } else if last {
                "└"
            } else {
                "├"
            };
            let styled = match state {
                LiveStepState::Done => theme.green(connector),
                LiveStepState::Running => theme.primary(connector),
                LiveStepState::Failed => theme.red(connector),
                LiveStepState::Pending => theme.muted(connector),
            };
            format!("{styled} ")
        };
        let index_badge = theme.muted(&format!("{step_num:02}"));
        let left = format!(" {rail}{glyph} {index_badge} {label}");
        let timer = dur
            .map(|d| theme.muted(&TerminalMode::format_duration(d)))
            .unwrap_or_default();
        let line = if timer.is_empty() {
            left
        } else {
            let tw = Theme::display_width(&timer);
            let max_l = inner.saturating_sub(tw + 2);
            let fitted = Theme::truncate_ellipsis(&left, max_l);
            let pad = inner.saturating_sub(Theme::display_width(&fitted) + tw + 1);
            format!("{fitted}{}{timer}", " ".repeat(pad))
        };
        if *state == LiveStepState::Running {
            rows.push(theme.surface_row(&line, inner));
        } else {
            rows.push(line);
        }
        if spaced && !last {
            let stem = match state {
                LiveStepState::Done => theme.green("│"),
                LiveStepState::Running => theme.primary("│"),
                LiveStepState::Failed => theme.red("│"),
                LiveStepState::Pending => theme.muted("│"),
            };
            rows.push(format!(" {stem}"));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_main_pane(
    mode: TerminalMode,
    width: usize,
    height: usize,
    command: &str,
    branch: Option<&str>,
    session_elapsed: Duration,
    active_banner: Option<(&str, Option<&str>, Duration)>,
    steps: &[LiveStepRow],
    logs: &[String],
    log_scroll: usize,
    follow_logs: bool,
) -> Vec<String> {
    let theme = mode.theme();
    let url = format!("vmux://{command}/{}", branch.unwrap_or("current"));
    let right = format!(
        "{} {}",
        theme.swatches(mode.theme),
        theme.muted(&TerminalMode::format_duration(session_elapsed))
    );
    let addr_w = width
        .saturating_sub(Theme::display_width(&right) + 3)
        .max(16);
    let addr = theme.surface_row(&theme.text(&format!("  {url}")), addr_w);
    let top_bar = format!("{addr}   {right}");
    let status_line = active_status_line(theme, active_banner, steps);
    let pane_h = height.saturating_sub(3).max(6);
    let log_box = build_logs_pane(mode, width, pane_h, logs, log_scroll, follow_logs);
    let mut out = vec![top_bar, status_line, String::new()];
    out.extend(log_box);
    out
}

#[allow(clippy::too_many_arguments)]
fn build_stacked(
    mode: TerminalMode,
    width: usize,
    height: usize,
    frame: usize,
    command: &str,
    branch: Option<&str>,
    completed: usize,
    total: usize,
    active_banner: Option<(&str, Option<&str>, Duration)>,
    steps: &[LiveStepRow],
    logs: &[String],
    log_scroll: usize,
    follow_logs: bool,
) -> Vec<String> {
    let theme = mode.theme();
    let bar = mode.gradient_bar(completed, total, 16, frame);
    let pct = (completed * 100).checked_div(total).unwrap_or(0);
    let head = format!(
        "{} {}  {bar} {}",
        theme.bold(&format!("vmux {command}")),
        theme.muted(branch.unwrap_or("current")),
        theme.muted(&format!("{pct}% {completed}/{total}"))
    );
    let status = active_status_line(theme, active_banner, steps);
    let rem = height.saturating_sub(2);
    let step_h = (rem / 3).clamp(5, 9);
    let log_h = rem.saturating_sub(step_h).max(5);
    let mut step_rows = Vec::new();
    push_pipeline_steps(
        &mut step_rows,
        theme,
        frame,
        width.saturating_sub(2),
        steps,
        step_h.saturating_sub(2),
    );
    let mut out = vec![head, status];
    out.extend(mode.pane_box("Pipeline", "", false, width, step_h, &step_rows));
    out.extend(build_logs_pane(
        mode,
        width,
        log_h,
        logs,
        log_scroll,
        follow_logs,
    ));
    out
}

fn active_status_line(
    theme: Theme,
    active_banner: Option<(&str, Option<&str>, Duration)>,
    steps: &[LiveStepRow],
) -> String {
    if let Some((banner, detail, dur)) = active_banner {
        let t = TerminalMode::format_duration(dur);
        return match detail.filter(|d| !d.is_empty()) {
            Some(d) => format!(
                " {} {}  {}",
                theme.gold(banner),
                theme.text(d),
                theme.muted(&t)
            ),
            None => format!(" {}  {}", theme.gold(banner), theme.muted(&t)),
        };
    }
    let active = steps
        .iter()
        .find(|(_, st, _, _)| *st == LiveStepState::Running);
    match active {
        Some((name, _, _, Some(detail))) if !detail.is_empty() => {
            format!(" {}  {}", theme.gold(name), theme.muted(detail))
        }
        Some((name, _, _, _)) => format!(" {}", theme.gold(name)),
        None => format!(" {}", theme.muted("Working...")),
    }
}

fn build_logs_pane(
    mode: TerminalMode,
    width: usize,
    height: usize,
    logs: &[String],
    log_scroll: usize,
    follow_logs: bool,
) -> Vec<String> {
    let theme = mode.theme();
    let visible = height.saturating_sub(2).max(1);
    let max_start = logs.len().saturating_sub(visible);
    let start = if follow_logs {
        max_start
    } else {
        log_scroll.min(max_start)
    };
    let end = (start + visible).min(logs.len());
    let badge = if follow_logs { "FOLLOW" } else { "PAUSED" };
    let title = if logs.is_empty() {
        "Logs".to_owned()
    } else {
        format!("Logs ({}-{} / {})", start + 1, end, logs.len())
    };
    let mut rows = Vec::with_capacity(visible);
    if logs.is_empty() {
        rows.push(format!(" {}", theme.muted("Waiting for build output...")));
    } else {
        for line in &logs[start..end] {
            let styled = if line.contains("error") || line.starts_with('!') {
                theme.red(line)
            } else if line.contains("warning") {
                theme.gold(line)
            } else {
                theme.text(line)
            };
            rows.push(format!(" {styled}"));
        }
    }
    mode.pane_box(&title, badge, true, width, height, &rows)
}

fn expanded_footer(mode: TerminalMode, width: usize, follow_logs: bool) -> String {
    let theme = mode.theme();
    let follow_label = if follow_logs { "pause" } else { "follow" };
    let text = format!(
        "{} {}  {} {}  {} {}  {} {}",
        theme.text("Ctrl+O / Esc"),
        theme.muted("collapse"),
        theme.text("↑↓ / jk"),
        theme.muted("scroll"),
        theme.text("f"),
        theme.muted(follow_label),
        theme.text("Ctrl+C"),
        theme.muted("cancel"),
    );
    Theme::truncate_ellipsis(&text, width)
}
