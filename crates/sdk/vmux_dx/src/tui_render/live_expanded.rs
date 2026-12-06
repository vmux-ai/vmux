use std::time::Duration;

use vmux_tui_dom::Theme;

use super::TerminalMode;
use super::live_panes::{active_status_line, bottom_bar, build_logs_pane, push_pipeline_steps};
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
    log_state: (usize, bool),
    layout_state: (bool, bool, bool, usize, bool),
) -> String {
    let width = usize::from(cols).max(52);
    let height = usize::from(rows).max(14);
    let (log_scroll, follow_logs) = log_state;
    let (sidebar_open, zoomed, focus_logs, step_scroll, embedded_page) = layout_state;
    let effective_steps = effective_step_rows(steps, active_banner);
    let (side_w, _) =
        Theme::desktop_split_widths(width, sidebar_open && !zoomed && !embedded_page, 32, 28, 42);
    let composed = if zoomed && !focus_logs {
        build_zoomed_pipeline(
            mode,
            (width, height, frame),
            (command, branch, session_elapsed, completed, total),
            &effective_steps,
            (step_scroll, follow_logs, embedded_page),
        )
    } else if side_w > 0 {
        let main_w = width.saturating_sub(side_w);
        let side = build_sidebar(
            mode,
            (side_w, height, frame),
            (command, branch, profile, free_bytes, session_elapsed),
            (completed, total, compiled_crates),
            &effective_steps,
            (!focus_logs, step_scroll),
        );
        let main = build_main_pane(
            mode,
            (main_w, height),
            (command, branch, session_elapsed, completed, total),
            active_banner,
            &effective_steps,
            logs,
            (log_scroll, follow_logs, focus_logs, false, false),
        );
        Theme::join_columns(&[side, main], "")
    } else if zoomed || (!embedded_page && !sidebar_open) {
        build_main_pane(
            mode,
            (width, height),
            (command, branch, session_elapsed, completed, total),
            active_banner,
            &effective_steps,
            logs,
            (log_scroll, follow_logs, true, zoomed, embedded_page),
        )
    } else {
        build_page_view(
            mode,
            (width, height, frame),
            (command, branch, session_elapsed, completed, total),
            active_banner,
            &effective_steps,
            logs,
            (log_scroll, follow_logs, focus_logs, step_scroll),
        )
    };
    composed
        .into_iter()
        .take(height)
        .collect::<Vec<_>>()
        .join("\n")
}

fn effective_step_rows(
    steps: &[LiveStepRow],
    active_banner: Option<(&str, Option<&str>, Duration)>,
) -> Vec<LiveStepRow> {
    if !steps.is_empty() {
        return steps.to_vec();
    }
    active_banner
        .map(|(banner, detail, dur)| {
            vec![(
                banner.to_owned(),
                LiveStepState::Running,
                Some(dur),
                detail.map(str::to_owned),
            )]
        })
        .unwrap_or_default()
}

fn build_sidebar(
    mode: TerminalMode,
    dims: (usize, usize, usize),
    meta_info: (&str, Option<&str>, Option<&str>, Option<u64>, Duration),
    counts: (usize, usize, u32),
    steps: &[LiveStepRow],
    focus_state: (bool, usize),
) -> Vec<String> {
    let (width, height, frame) = dims;
    let (command, branch, profile, free_bytes, session_elapsed) = meta_info;
    let (completed, total, compiled_crates) = counts;
    let (focused, step_scroll) = focus_state;
    let theme = mode.theme();
    let inner = width.saturating_sub(1);
    let mut rows = vec![theme.space_header_row(branch.unwrap_or("current"), false, inner)];
    let mut meta = format!("{command} · {}", profile.unwrap_or("dev"));
    if let Some(free) = free_bytes {
        meta.push_str(&format!(" · {:.0} GiB", TerminalMode::gib(free)));
    }
    rows.push(format!("   {}", theme.muted(&meta)));
    rows.push(String::new());
    rows.push(format!(" {}", theme.muted("PROGRESS")));
    let bar = mode.gradient_bar(
        completed,
        total,
        inner.saturating_sub(4).clamp(12, 24),
        frame,
    );
    rows.push(format!(" {bar}"));
    let elapsed = TerminalMode::format_elapsed(session_elapsed);
    let stats = match (completed * 100).checked_div(total) {
        Some(pct) if compiled_crates > 0 => {
            format!(" {pct:>3}% · {completed}/{total} · {compiled_crates} crates · {elapsed}")
        }
        Some(pct) => format!(" {pct:>3}% · {completed}/{total} · {elapsed}"),
        None => format!(" Preparing... · {elapsed}"),
    };
    rows.push(theme.muted(&stats));
    rows.push(String::new());
    let head = if focused {
        theme.fg_bold(theme.palette().gold, "PIPELINE")
    } else {
        theme.primary("PIPELINE")
    };
    let badge = if total > 0 {
        theme.muted(&format!(" {completed}/{total}"))
    } else {
        String::new()
    };
    rows.push(format!(" {head}{badge}"));
    let max_steps = height.saturating_sub(rows.len()).max(1);
    push_pipeline_steps(
        &mut rows,
        theme,
        frame,
        inner,
        steps,
        max_steps,
        focused.then_some(step_scroll),
    );
    theme.sidebar_column(&rows, width, height, focused)
}

fn build_zoomed_pipeline(
    mode: TerminalMode,
    dims: (usize, usize, usize),
    summary: (&str, Option<&str>, Duration, usize, usize),
    steps: &[LiveStepRow],
    view: (usize, bool, bool),
) -> Vec<String> {
    let (width, height, frame) = dims;
    let (command, branch, session_elapsed, completed, total) = summary;
    let (step_scroll, follow_logs, embedded_page) = view;
    let theme = mode.theme();
    let pane_h = height.saturating_sub(1).max(4);
    let mut rows = Vec::new();
    push_pipeline_steps(
        &mut rows,
        theme,
        frame,
        width.saturating_sub(2),
        steps,
        pane_h.saturating_sub(2),
        Some(step_scroll),
    );
    let mut out = theme.pane_box_rows("Pipeline", "ZOOM", true, width, pane_h, &rows);
    out.push(bottom_bar(
        theme,
        width,
        command,
        branch,
        session_elapsed,
        completed,
        total,
        follow_logs,
        true,
        embedded_page,
    ));
    out
}

fn build_main_pane(
    mode: TerminalMode,
    dims: (usize, usize),
    summary: (&str, Option<&str>, Duration, usize, usize),
    active_banner: Option<(&str, Option<&str>, Duration)>,
    steps: &[LiveStepRow],
    logs: &[String],
    view: (usize, bool, bool, bool, bool),
) -> Vec<String> {
    let (width, height) = dims;
    let (command, branch, session_elapsed, completed, total) = summary;
    let (log_scroll, follow_logs, focused, zoomed, embedded_page) = view;
    let theme = mode.theme();
    let status_line = theme.canvas_row(&active_status_line(theme, active_banner, steps), width);
    let pane_h = height.saturating_sub(2).max(4);
    let log_box = build_logs_pane(mode, width, pane_h, logs, log_scroll, follow_logs, focused);
    let footer = bottom_bar(
        theme,
        width,
        command,
        branch,
        session_elapsed,
        completed,
        total,
        follow_logs,
        zoomed,
        embedded_page,
    );
    let mut out = Vec::with_capacity(height);
    out.push(status_line);
    out.extend(log_box);
    out.push(footer);
    out
}

fn build_page_view(
    mode: TerminalMode,
    dims: (usize, usize, usize),
    summary: (&str, Option<&str>, Duration, usize, usize),
    active_banner: Option<(&str, Option<&str>, Duration)>,
    steps: &[LiveStepRow],
    logs: &[String],
    view: (usize, bool, bool, usize),
) -> Vec<String> {
    let (width, height, frame) = dims;
    let (command, branch, session_elapsed, completed, total) = summary;
    let (log_scroll, follow_logs, focus_logs, step_scroll) = view;
    let theme = mode.theme();
    let bar = mode.gradient_bar(completed, total, 16, frame);
    let summary = match (completed * 100).checked_div(total) {
        Some(pct) => format!("{pct}% {completed}/{total}"),
        None => "Preparing...".to_owned(),
    };
    let head = theme.canvas_row(
        &format!(
            " {} {}  {bar} {}",
            theme.bold(&format!("vmux {command}")),
            theme.muted(branch.unwrap_or("current")),
            theme.muted(&summary)
        ),
        width,
    );
    let status = theme.canvas_row(&active_status_line(theme, active_banner, steps), width);
    let rem = height.saturating_sub(3);
    let body = if width >= 88 {
        let left_w = ((width * 36) / 100).clamp(30, 44);
        let right_w = width.saturating_sub(left_w);
        let mut step_rows = Vec::new();
        push_pipeline_steps(
            &mut step_rows,
            theme,
            frame,
            left_w.saturating_sub(2),
            steps,
            rem.saturating_sub(2),
            (!focus_logs).then_some(step_scroll),
        );
        let left = theme.pane_box_rows("Pipeline", "", !focus_logs, left_w, rem, &step_rows);
        let right = build_logs_pane(
            mode,
            right_w,
            rem,
            logs,
            log_scroll,
            follow_logs,
            focus_logs,
        );
        Theme::join_columns(&[left, right], "")
    } else {
        let step_h = (rem / 3).clamp(4, 9);
        let log_h = rem.saturating_sub(step_h).max(4);
        let mut step_rows = Vec::new();
        push_pipeline_steps(
            &mut step_rows,
            theme,
            frame,
            width.saturating_sub(2),
            steps,
            step_h.saturating_sub(2),
            (!focus_logs).then_some(step_scroll),
        );
        let mut stacked =
            theme.pane_box_rows("Pipeline", "", !focus_logs, width, step_h, &step_rows);
        stacked.extend(build_logs_pane(
            mode,
            width,
            log_h,
            logs,
            log_scroll,
            follow_logs,
            focus_logs,
        ));
        stacked
    };
    let mut out = vec![head, status];
    out.extend(body);
    out.push(bottom_bar(
        theme,
        width,
        command,
        branch,
        session_elapsed,
        completed,
        total,
        follow_logs,
        false,
        true,
    ));
    out
}
