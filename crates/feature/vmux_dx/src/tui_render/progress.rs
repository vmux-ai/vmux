use std::time::Duration;

use vmux_tui::Theme;

use super::{Mascot, NoticeStyle, TerminalMode};

impl TerminalMode {
    pub(crate) fn active_line(
        self,
        frame: usize,
        completed: usize,
        total: usize,
        step_name: &str,
        elapsed: Duration,
        detail: Option<&str>,
    ) -> String {
        let theme = self.theme();
        let spinner = theme.primary(Self::spinner(frame));
        let bar = self.gradient_bar(completed, total, 16, frame);
        let label = theme.bold(step_name);
        let timer = theme.muted(&Self::format_duration(elapsed));
        let hint = match detail {
            Some(text) if !text.is_empty() => format!("  {}", theme.muted(text)),
            _ => String::new(),
        };
        let count = if total > 0 {
            let current = (completed + 1).min(total);
            let pct = (completed * 100) / total;
            format!(" {}", theme.muted(&format!("{current}/{total} {pct:>2}%")))
        } else {
            String::new()
        };
        let raw = format!(
            "{}  {spinner} {bar}{count}  {label}{hint}  {timer}",
            theme.muted("│")
        );
        Theme::truncate_ellipsis(&raw, usize::from(self.width))
    }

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
            NoticeStyle::Info => (theme.primary("·"), theme.text(text)),
            NoticeStyle::Warning => (theme.gold("!"), theme.gold(text)),
            NoticeStyle::Detail => (theme.muted("·"), theme.muted(text)),
        };
        format!("{}  {glyph} {styled}\n", theme.muted("│"))
    }
}
