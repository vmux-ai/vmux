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
    step_name: &str,
    step_elapsed: Duration,
    detail: Option<&str>,
    recent_done: &[(String, Duration)],
    recent_logs: &[String],
) -> String {
    let theme = mode.theme();
    let width = usize::from(mode.width).clamp(48, 88);
    let inner = width.saturating_sub(4);

    let mut title = format!("vmux {command}");
    if let Some(branch) = branch {
        title.push_str(&format!(" · {branch}"));
    }
    if let Some(profile) = profile {
        title.push_str(&format!(" · {profile}"));
    }
    let mut right = String::new();
    if let Some(free) = free_bytes {
        right.push_str(&format!("{:.0} GiB · ", TerminalMode::gib(free)));
    }
    right.push_str(&TerminalMode::format_duration(session_elapsed));

    let title_styled = theme.bold(&format!(" {title} "));
    let right_styled = theme.muted(&format!(" {right} "));
    let used = 4 + Theme::display_width(&title_styled) + Theme::display_width(&right_styled);
    let fill = width.saturating_sub(used).max(1);
    let top = format!(
        "{}{title_styled}{}{right_styled}{}",
        theme.muted("╭─"),
        theme.muted(&"─".repeat(fill)),
        theme.muted("─╮"),
    );

    let mut rows: Vec<String> = Vec::new();
    let spin = theme.primary(TerminalMode::spinner(frame));
    let bar = mode.gradient_bar(completed, total, 10, frame);
    let mut meta = String::new();
    if total > 0 {
        let current = (completed + 1).min(total);
        meta.push_str(&format!(" {current}/{total}"));
    }
    if compiled_crates > 0 {
        meta.push_str(&format!(" · {compiled_crates} crates"));
    }
    let step_timer = theme.muted(&TerminalMode::format_duration(step_elapsed));
    rows.push(format!(
        "{spin} {}  {bar}{}  {step_timer}",
        theme.bold(step_name),
        theme.muted(&meta)
    ));

    if let Some(detail) = detail
        && !detail.is_empty()
    {
        rows.push(format!("  {}", theme.text(detail)));
    }

    if !recent_done.is_empty() {
        let mut done_parts = Vec::new();
        for (name, dur) in recent_done.iter().rev().take(2).rev() {
            done_parts.push(format!(
                "{} {} {}",
                theme.green("✓"),
                theme.muted(name),
                theme.muted(&TerminalMode::format_duration(*dur))
            ));
        }
        rows.push(format!("  {}", done_parts.join("   ")));
    }

    for line in recent_logs.iter().take(4) {
        rows.push(format!("  {} {}", theme.muted("›"), theme.muted(line)));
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
