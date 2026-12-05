use std::time::Duration;

use vmux_tui::Theme;

use super::{Mascot, NoticeStyle, TerminalMode};

impl TerminalMode {
    pub(crate) fn step_banner(self, completed: usize, total: usize, step_name: &str) -> String {
        let theme = self.theme();
        let badge = if total > 0 {
            let current = (completed + 1).min(total);
            theme.primary(&format!("[{current}/{total}]"))
        } else {
            theme.primary("▸")
        };
        format!(
            "{}\n{}  {badge} {}  {}\n",
            theme.muted("│"),
            theme.muted("├"),
            theme.bold(step_name),
            theme.muted(Mascot::from_step_name(step_name).quip())
        )
    }

    pub(crate) fn step_done_line(
        self,
        step_name: &str,
        detail: Option<&str>,
        elapsed: Duration,
    ) -> String {
        let theme = self.theme();
        let node = theme.green("✓");
        let timer = theme.muted(&Self::format_duration(elapsed));
        match detail {
            Some(detail) if !detail.is_empty() => {
                format!(
                    "{}  {node} {}  {}  {timer}\n",
                    theme.muted("│"),
                    theme.text(step_name),
                    theme.muted(detail)
                )
            }
            _ => format!(
                "{}  {node} {}  {timer}\n",
                theme.muted("│"),
                theme.text(step_name)
            ),
        }
    }

    pub(crate) fn step_fail_line(self, step_name: &str, elapsed: Duration) -> String {
        let theme = self.theme();
        let node = theme.red("✗");
        let timer = theme.muted(&Self::format_duration(elapsed));
        format!(
            "{}  {node} {}  {timer}\n",
            theme.muted("│"),
            theme.red(step_name)
        )
    }

    pub(crate) fn notice_line(self, tone: NoticeStyle, text: &str) -> String {
        let theme = self.theme();
        let (glyph, styled) = match tone {
            NoticeStyle::Detail => (theme.muted("·"), theme.muted(text)),
        };
        format!("{}  {glyph} {styled}\n", theme.muted("│"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LiveStepState {
    Pending,
    Running,
    Done,
    Failed,
}

pub(crate) type LiveStepRow = (String, LiveStepState, Option<Duration>, Option<String>);

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_live_box(
    mode: TerminalMode,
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
    recent_logs: &[String],
) -> String {
    let theme = mode.theme();
    let width = usize::from(mode.width).clamp(52, 92);
    let inner = width.saturating_sub(4);

    let title_styled = theme.bold(&format!(" vmux {command} "));
    let right_styled = theme.muted(&format!(
        " {} ",
        TerminalMode::format_duration(session_elapsed)
    ));
    let used = 4 + Theme::display_width(&title_styled) + Theme::display_width(&right_styled);
    let fill = width.saturating_sub(used).max(1);
    let top = format!(
        "{}{title_styled}{}{right_styled}{}",
        theme.muted("╭─"),
        theme.muted(&"─".repeat(fill)),
        theme.muted("─╮"),
    );

    let mut rows: Vec<String> = Vec::new();
    push_dx_header(
        &mut rows,
        mode,
        frame,
        inner,
        branch,
        profile,
        free_bytes,
        completed,
        total,
        compiled_crates,
        active_banner,
        steps,
    );

    if !steps.is_empty() {
        rows.push(theme.muted(&"─".repeat(inner)));
        push_step_rows(&mut rows, theme, frame, inner, steps);
    }

    if !recent_logs.is_empty() {
        rows.push(theme.muted(&"─".repeat(inner)));
        for line in recent_logs.iter().rev().take(3).rev() {
            rows.push(format!("  {} {}", theme.muted("›"), theme.muted(line)));
        }
    }

    let mut out = Vec::with_capacity(rows.len() + 2);
    out.push(Theme::truncate_ellipsis(&top, width));
    for row in rows {
        let fitted = Theme::truncate_ellipsis(&row, inner);
        let pad = inner.saturating_sub(Theme::display_width(&fitted));
        out.push(format!(
            "{} {fitted}{} {}",
            theme.muted("│"),
            " ".repeat(pad),
            theme.muted("│")
        ));
    }
    out.push(theme.muted(&format!("╰{}╯", "─".repeat(width.saturating_sub(2)))));
    out.join("\n")
}

#[allow(clippy::too_many_arguments)]
fn push_dx_header(
    rows: &mut Vec<String>,
    mode: TerminalMode,
    frame: usize,
    inner: usize,
    branch: Option<&str>,
    profile: Option<&str>,
    free_bytes: Option<u64>,
    completed: usize,
    total: usize,
    compiled_crates: u32,
    active_banner: Option<(&str, Option<&str>, Duration)>,
    steps: &[LiveStepRow],
) {
    let theme = mode.theme();
    let bar = mode.gradient_bar(completed, total, 20, frame);
    let pct_meta = match (completed * 100).checked_div(total) {
        Some(pct) => format!(" {pct:>3}% {completed}/{total}"),
        None => String::new(),
    };
    let spin = theme.primary(TerminalMode::spinner(frame));
    let left_r1 = format!(
        "{} {bar}{} {spin}",
        theme.muted("Build:  "),
        theme.muted(&pct_meta)
    );

    let status_text = if let Some((banner, detail, _)) = active_banner {
        match detail.filter(|d| !d.is_empty()) {
            Some(d) => format!("{}  {}", theme.gold(banner), theme.text(d)),
            None => theme.gold(banner),
        }
    } else {
        let active = steps
            .iter()
            .find(|(_, st, _, _)| *st == LiveStepState::Running);
        let name = active.map_or("Working", |(n, _, _, _)| n.as_str());
        let detail = active.and_then(|(_, _, _, d)| d.as_deref());
        if compiled_crates > 0 {
            format!(
                "{} {}",
                theme.gold(name),
                theme.muted(&format!(
                    "· {compiled_crates} crates{}",
                    detail.map(|d| format!(" · {d}")).unwrap_or_default()
                ))
            )
        } else if let Some(d) = detail {
            format!("{} {}", theme.gold(name), theme.muted(d))
        } else {
            theme.gold(name)
        }
    };
    let left_r2 = format!("{} {status_text}", theme.muted("Status: "));

    if inner >= 74 {
        let col1_w = 50usize.min(inner.saturating_sub(24));
        let right_r1 = format!(
            "{} {}",
            theme.muted("Branch: "),
            theme.text(branch.unwrap_or("current"))
        );
        let mut prof = profile.unwrap_or("dev").to_string();
        if let Some(free) = free_bytes {
            prof.push_str(&format!(" · {:.0} GiB", TerminalMode::gib(free)));
        }
        let right_r2 = format!("{} {}", theme.muted("Profile:"), theme.muted(&prof));
        for (left, right) in [(left_r1, right_r1), (left_r2, right_r2)] {
            let fitted = Theme::truncate_ellipsis(&left, col1_w);
            let pad = col1_w.saturating_sub(Theme::display_width(&fitted));
            rows.push(format!("{fitted}{}  {right}", " ".repeat(pad)));
        }
    } else {
        rows.push(left_r1);
        rows.push(left_r2);
    }
}

fn push_step_rows(
    rows: &mut Vec<String>,
    theme: Theme,
    frame: usize,
    inner: usize,
    steps: &[LiveStepRow],
) {
    for (name, state, dur, detail) in steps {
        let (glyph, label) = match state {
            LiveStepState::Done => (theme.green("✓"), theme.muted(name)),
            LiveStepState::Running => (
                theme.primary(TerminalMode::spinner(frame)),
                theme.bold(name),
            ),
            LiveStepState::Failed => (theme.red("✗"), theme.red(name)),
            LiveStepState::Pending => (theme.muted("·"), theme.muted(name)),
        };
        let detail_text = detail
            .as_deref()
            .filter(|d| !d.is_empty())
            .map(|d| format!("  {}", theme.muted(d)))
            .unwrap_or_default();
        let left = format!("  {glyph} {label}{detail_text}");
        let right_timer = dur
            .map(|d| theme.muted(&TerminalMode::format_duration(d)))
            .unwrap_or_default();
        if right_timer.is_empty() {
            rows.push(left);
        } else {
            let rw = Theme::display_width(&right_timer);
            let max_l = inner.saturating_sub(rw + 2);
            let fitted_l = Theme::truncate_ellipsis(&left, max_l);
            let pad = inner.saturating_sub(Theme::display_width(&fitted_l) + rw);
            rows.push(format!("{fitted_l}{}{right_timer}", " ".repeat(pad)));
        }
    }
}
