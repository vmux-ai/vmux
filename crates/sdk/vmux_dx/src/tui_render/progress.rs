use std::time::Duration;

use super::bars::{BarRenderer, ByteSize, DurationFormat, FrameSpinner};
use super::{Mascot, NoticeStyle, TerminalMode, TerminalModeOps};
use crate::tui_theme::{TextMeasure, Theme};

#[derive(Clone, Copy)]
pub(crate) struct ProgressRenderer(pub(crate) TerminalMode);

impl ProgressRenderer {
    pub(crate) fn step_banner(self, completed: usize, total: usize, step_name: &str) -> String {
        let theme = TerminalModeOps(self.0).theme();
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

    pub(crate) fn step_fail_line(self, step_name: &str, elapsed: Duration) -> String {
        let theme = TerminalModeOps(self.0).theme();
        let node = theme.red("✗");
        let timer = theme.muted(&DurationFormat(elapsed).short());
        format!(
            "{}  {node} {}  {timer}\n",
            theme.muted("│"),
            theme.red(step_name)
        )
    }

    pub(crate) fn notice_line(self, tone: NoticeStyle, text: &str) -> String {
        let theme = TerminalModeOps(self.0).theme();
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LiveProgressSummary<'a> {
    pub(crate) completed: usize,
    pub(crate) effective_total: usize,
    pub(crate) compiled_crates: u32,
    pub(crate) progress_permille: Option<u16>,
    pub(crate) active_label: Option<&'a str>,
    pub(crate) active_detail: Option<&'a str>,
    pub(crate) active_elapsed: Option<Duration>,
    pub(crate) effective_steps: Vec<LiveStepRow>,
}

impl<'a> LiveProgressSummary<'a> {
    pub(crate) fn new(
        completed: usize,
        total: usize,
        compiled_crates: u32,
        active_banner: Option<(&'a str, Option<&'a str>, Duration)>,
        steps: &'a [LiveStepRow],
    ) -> Self {
        let effective_steps = if !steps.is_empty() {
            steps.to_vec()
        } else if let Some((b, d, dur)) = active_banner {
            vec![(
                b.to_owned(),
                LiveStepState::Running,
                Some(dur),
                d.map(str::to_owned),
            )]
        } else {
            Vec::new()
        };
        let effective_total = total.max(effective_steps.len());
        let progress_permille = (effective_total > 0).then(|| {
            let done = completed.min(effective_total);
            let base = (done * 1000) / effective_total;
            let in_step = if done < effective_total && compiled_crates > 0 {
                let c = usize::try_from(compiled_crates).unwrap_or(usize::MAX);
                ((1000 / effective_total) * ((c * 900) / (c + 4)).min(900)) / 1000
            } else {
                0
            };
            u16::try_from((base + in_step).min(1000)).unwrap_or(1000)
        });
        let (active_label, active_detail, active_elapsed) = match active_banner {
            Some((b, d, dur)) => (Some(b), d.filter(|s| !s.is_empty()), Some(dur)),
            None => steps
                .iter()
                .find(|(_, st, _, _)| *st == LiveStepState::Running)
                .map_or((None, None, None), |(n, _, _, d)| {
                    (
                        Some(n.as_str()),
                        d.as_deref().filter(|s| !s.is_empty()),
                        None,
                    )
                }),
        };
        Self {
            completed,
            effective_total,
            compiled_crates,
            progress_permille,
            active_label,
            active_detail,
            active_elapsed,
            effective_steps,
        }
    }

    pub(crate) fn percent(&self) -> Option<usize> {
        self.progress_permille.map(|p| usize::from(p) / 10)
    }

    pub(crate) fn render_bar(&self, mode: TerminalMode, width: usize, frame: usize) -> String {
        match self.progress_permille {
            Some(permille) => BarRenderer(mode).gradient_bar_permille(permille, width),
            None => {
                BarRenderer(mode).gradient_bar(self.completed, self.effective_total, width, frame)
            }
        }
    }

    pub(crate) fn fallback_status(&self) -> &'static str {
        if self.effective_total == 0 {
            "Preparing..."
        } else {
            "Working..."
        }
    }

    pub(crate) fn active_status_styled(&self, theme: Theme, include_elapsed: bool) -> String {
        let Some(label) = self.active_label else {
            return theme.muted(self.fallback_status());
        };
        let mut out = theme.gold(label);
        if let Some(detail) = self.active_detail {
            let banner = self.active_elapsed.is_some();
            let sep = if include_elapsed && banner { " " } else { "  " };
            let text = if banner {
                theme.text(detail)
            } else {
                theme.muted(detail)
            };
            out.push_str(&format!("{sep}{text}"));
        }
        if include_elapsed && let Some(dur) = self.active_elapsed {
            let elapsed = DurationFormat::elapsed(DurationFormat(dur));
            out.push_str(&format!("  {}", theme.muted(&elapsed)));
        }
        out
    }
}

pub(crate) struct LiveBoxRenderer<'a> {
    pub(crate) mode: TerminalMode,
    pub(crate) frame: usize,
    pub(crate) command: &'a str,
    pub(crate) branch: Option<&'a str>,
    pub(crate) profile: Option<&'a str>,
    pub(crate) free_bytes: Option<u64>,
    pub(crate) session_elapsed: Duration,
    pub(crate) completed: usize,
    pub(crate) total: usize,
    pub(crate) compiled_crates: u32,
    pub(crate) active_banner: Option<(&'a str, Option<&'a str>, Duration)>,
    pub(crate) steps: &'a [LiveStepRow],
    pub(crate) recent_logs: &'a [String],
}

impl LiveBoxRenderer<'_> {
    pub(crate) fn render(&self) -> String {
        let theme = TerminalModeOps(self.mode).theme();
        let width = usize::from(self.mode.width).clamp(52, 108);
        let inner = width.saturating_sub(4);
        let progress = LiveProgressSummary::new(
            self.completed,
            self.total,
            self.compiled_crates,
            self.active_banner,
            self.steps,
        );

        let title_styled = theme.bold(&format!(" vmux {} ", self.command));
        let right_styled = theme.muted(&format!(
            " Ctrl+O expand · {} ",
            DurationFormat(self.session_elapsed).elapsed()
        ));
        let used = 4
            + TextMeasure(&title_styled).display_width()
            + TextMeasure(&right_styled).display_width();
        let fill = width.saturating_sub(used).max(1);
        let top = format!(
            "{}{title_styled}{}{right_styled}{}",
            theme.muted("╭─"),
            theme.muted(&"─".repeat(fill)),
            theme.muted("─╮"),
        );

        let mut rows: Vec<String> = Vec::new();
        LiveHeaderRenderer {
            mode: self.mode,
            frame: self.frame,
            branch: self.branch,
            profile: self.profile,
            free_bytes: self.free_bytes,
            progress: &progress,
        }
        .push_rows(&mut rows, inner);

        if let Some(latest) = self.recent_logs.last() {
            rows.push(format!("{} {}", theme.muted("›"), theme.muted(latest)));
        }

        let mut out = Vec::with_capacity(rows.len() + 2);
        out.push(TextMeasure(&top).truncate_ellipsis(width));
        for row in rows {
            let fitted = TextMeasure(&row).truncate_ellipsis(inner);
            let pad = inner.saturating_sub(TextMeasure(&fitted).display_width());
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
}

struct LiveHeaderRenderer<'a> {
    mode: TerminalMode,
    frame: usize,
    branch: Option<&'a str>,
    profile: Option<&'a str>,
    free_bytes: Option<u64>,
    progress: &'a LiveProgressSummary<'a>,
}

impl LiveHeaderRenderer<'_> {
    fn push_rows(&self, rows: &mut Vec<String>, inner: usize) {
        let theme = TerminalModeOps(self.mode).theme();
        let bar_width = if inner >= 74 { 18 } else { 14 };
        let bar = self.progress.render_bar(self.mode, bar_width, self.frame);
        let pct_meta = match self.progress.percent() {
            Some(pct) if self.progress.compiled_crates > 0 => format!(
                " {pct:>3}% {}/{} · {} crates",
                self.progress.completed,
                self.progress.effective_total,
                self.progress.compiled_crates
            ),
            Some(pct) => format!(
                " {pct:>3}% {}/{}",
                self.progress.completed, self.progress.effective_total
            ),
            None => format!(" {}", self.progress.fallback_status()),
        };
        let spin = theme.primary(FrameSpinner(self.frame).glyph());
        let left_r1 = format!(
            "{} {bar}{} {spin}",
            theme.muted("Build:  "),
            theme.muted(&pct_meta)
        );
        let status_text = self.progress.active_status_styled(theme, false);
        let left_r2 = format!("{} {status_text}", theme.muted("Status: "));

        if inner >= 74 {
            let right_r1 = format!(
                "{} {}",
                theme.muted("Branch: "),
                theme.text(self.branch.unwrap_or("current"))
            );
            let mut prof = self.profile.unwrap_or("dev").to_string();
            if let Some(free) = self.free_bytes {
                prof.push_str(&format!(" · {:.0} GiB", ByteSize(free).gib()));
            }
            let right_r2 = format!("{} {}", theme.muted("Profile:"), theme.muted(&prof));
            let max_right = TextMeasure(&right_r1)
                .display_width()
                .max(TextMeasure(&right_r2).display_width());
            let right_w = max_right.min(inner.saturating_sub(54).max(20));
            let col1_w = inner.saturating_sub(right_w + 2);
            for (left, right) in [(left_r1, right_r1), (left_r2, right_r2)] {
                let fitted_left = TextMeasure(&left).truncate_ellipsis(col1_w);
                let fitted_right = TextMeasure(&right).truncate_ellipsis(right_w);
                let pad = col1_w.saturating_sub(TextMeasure(&fitted_left).display_width());
                rows.push(format!("{fitted_left}{}  {fitted_right}", " ".repeat(pad)));
            }
        } else {
            rows.push(left_r1);
            rows.push(left_r2);
        }
    }
}
