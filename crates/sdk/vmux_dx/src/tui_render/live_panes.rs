use std::time::Duration;

use vmux_tui_dom::Theme;

use super::TerminalMode;
use super::progress::{LiveStepRow, LiveStepState};

pub(super) fn push_pipeline_steps(
    rows: &mut Vec<String>,
    theme: Theme,
    frame: usize,
    inner: usize,
    steps: &[LiveStepRow],
    max_steps: usize,
    manual_scroll: Option<usize>,
) {
    if steps.is_empty() {
        return;
    }
    let spaced = steps.len().saturating_mul(2).saturating_sub(1) <= max_steps;
    let visible = if spaced { steps.len() } else { max_steps };
    let max_start = steps.len().saturating_sub(visible);
    let start = match manual_scroll {
        Some(offset) => offset.min(max_start),
        None if steps.len() > visible => steps
            .iter()
            .position(|(_, st, _, _)| *st == LiveStepState::Running)
            .unwrap_or(0)
            .saturating_sub(visible / 2)
            .min(max_start),
        None => 0,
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
            let ch = if step_num == 1 && !last {
                "┌"
            } else if last {
                "└"
            } else {
                "├"
            };
            format!("{} ", style_state(theme, *state, ch))
        };
        let left = format!(
            " {rail}{glyph} {} {label}",
            theme.muted(&format!("{step_num:02}"))
        );
        let timer = dur
            .map(|d| theme.muted(&TerminalMode::format_duration(d)))
            .unwrap_or_default();
        let line = if timer.is_empty() {
            left
        } else {
            let tw = Theme::display_width(&timer);
            let fitted = Theme::truncate_ellipsis(&left, inner.saturating_sub(tw + 2));
            let pad = inner.saturating_sub(Theme::display_width(&fitted) + tw + 1);
            format!("{fitted}{}{timer}", " ".repeat(pad))
        };
        rows.push(if *state == LiveStepState::Running {
            theme.surface_row(&line, inner)
        } else {
            line
        });
        if spaced && !last {
            rows.push(format!(" {}", style_state(theme, *state, "│")));
        }
    }
}

fn style_state(theme: Theme, state: LiveStepState, text: &str) -> String {
    match state {
        LiveStepState::Done => theme.green(text),
        LiveStepState::Running => theme.primary(text),
        LiveStepState::Failed => theme.red(text),
        LiveStepState::Pending => theme.muted(text),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn bottom_bar(
    theme: Theme,
    width: usize,
    command: &str,
    branch: Option<&str>,
    session_elapsed: Duration,
    completed: usize,
    total: usize,
    follow_logs: bool,
    zoomed: bool,
    embedded_page: bool,
) -> String {
    let elapsed = TerminalMode::format_elapsed(session_elapsed);
    let follow_label = if follow_logs { "pause" } else { "follow" };
    let zoom_tag = if zoomed { " · ZOOM" } else { "" };
    if embedded_page {
        let text = format!(
            " {}{}  {}  {}  {}  {}  {}",
            theme.muted(&elapsed),
            theme.gold(zoom_tag),
            theme.muted("^O collapse"),
            theme.muted("z zoom"),
            theme.muted("Tab pane"),
            theme.muted("↑↓ scroll"),
            theme.muted(&format!("f {follow_label}")),
        );
        return theme.canvas_row(&text, width);
    }
    let p = theme.palette();
    let url = format!("vmux://{command}/{}", branch.unwrap_or("current"));
    let mid = format!(" {url}{zoom_tag} · ^O close · s/z/Tab · ↑↓ · f {follow_label} ");
    let badge = match (completed * 100).checked_div(total) {
        Some(pct) => format!(" {pct}% {completed}/{total} · {elapsed} "),
        None => format!(" {elapsed} "),
    };
    theme.status_bar_row(p.primary, &format!(" ● {command} "), &mid, &badge, width)
}

pub(super) fn active_status_line(
    theme: Theme,
    active_banner: Option<(&str, Option<&str>, Duration)>,
    steps: &[LiveStepRow],
) -> String {
    if let Some((banner, detail, dur)) = active_banner {
        let t = TerminalMode::format_elapsed(dur);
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
    match steps
        .iter()
        .find(|(_, st, _, _)| *st == LiveStepState::Running)
    {
        Some((name, _, _, Some(detail))) if !detail.is_empty() => {
            format!(" {}  {}", theme.gold(name), theme.muted(detail))
        }
        Some((name, _, _, _)) => format!(" {}", theme.gold(name)),
        None => format!(" {}", theme.muted("Working...")),
    }
}

pub(super) fn build_logs_pane(
    mode: TerminalMode,
    width: usize,
    height: usize,
    logs: &[String],
    log_scroll: usize,
    follow_logs: bool,
    focused: bool,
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
    theme.pane_box_rows(&title, badge, focused, width, height, &rows)
}
