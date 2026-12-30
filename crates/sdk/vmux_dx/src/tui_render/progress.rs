use std::fmt;
use std::time::Duration;

use super::bars::{ByteSize, DurationFormat, FrameSpinner};
use super::{Mascot, TerminalMode, TerminalModeOps};
use crate::tui_theme::{Rgb, TextMeasure, Theme};

pub(crate) struct ProgressRenderer(pub(crate) String);

impl From<(TerminalMode, usize, usize, &str)> for ProgressRenderer {
    fn from((mode, completed, total, step_name): (TerminalMode, usize, usize, &str)) -> Self {
        let theme = TerminalModeOps(mode).theme();
        let badge = if total > 0 {
            let current = (completed + 1).min(total);
            theme.primary(&format!("[{current}/{total}]"))
        } else {
            theme.primary("▸")
        };
        let quip: &str = Mascot::from(step_name).into();
        Self(format!(
            "{}\n{}  {badge} {}  {}\n",
            theme.muted("│"),
            theme.muted("├"),
            theme.bold(step_name),
            theme.muted(quip)
        ))
    }
}

impl From<(TerminalMode, &str, Duration)> for ProgressRenderer {
    fn from((mode, step_name, elapsed): (TerminalMode, &str, Duration)) -> Self {
        let theme = TerminalModeOps(mode).theme();
        let red = theme.palette.red;
        let (node, styled_name) = if theme.color {
            (format!("{red}✗\x1b[0m"), format!("{red}{step_name}\x1b[0m"))
        } else {
            ("✗".to_owned(), step_name.to_owned())
        };
        let timer = theme.muted(&DurationFormat(elapsed).to_string());
        Self(format!(
            "{}  {node} {styled_name}  {timer}\n",
            theme.muted("│")
        ))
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
pub(crate) struct LiveProgressSummary {
    pub(crate) theme: Theme,
    pub(crate) frame: usize,
    pub(crate) completed: usize,
    pub(crate) effective_total: usize,
    pub(crate) compiled_crates: u32,
    pub(crate) progress_permille: Option<u16>,
    pub(crate) fallback_status: &'static str,
    pub(crate) active_status: String,
    pub(crate) effective_steps: Vec<LiveStepRow>,
}

impl fmt::Display for LiveProgressSummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let width = f.width().unwrap_or(16);
        let p = self.theme.palette;
        let filled = match self.progress_permille {
            Some(permille) => (usize::from(permille.min(1000)) * width) / 1000,
            None => ((self.completed.min(self.effective_total)) * width)
                .checked_div(self.effective_total)
                .unwrap_or(0),
        };
        let indeterminate = self.progress_permille.is_none() && self.effective_total == 0;
        let pulse = self.frame % width.max(1);
        for index in 0..width {
            let rgb = Rgb::from((p.primary, p.accent, index, width.saturating_sub(1).max(1)));
            let active = if indeterminate {
                index.abs_diff(pulse) <= 1
            } else {
                index < filled
            };
            if active {
                if self.theme.color {
                    write!(f, "\x1b[38;2;{};{};{}m█\x1b[0m", rgb.0, rgb.1, rgb.2)?;
                } else {
                    f.write_str("█")?;
                }
            } else {
                f.write_str(&self.theme.muted("░"))?;
            }
        }
        Ok(())
    }
}

impl<'a>
    From<(
        Theme,
        usize,
        bool,
        usize,
        usize,
        u32,
        Option<(&'a str, Option<&'a str>, Duration)>,
        &'a [LiveStepRow],
    )> for LiveProgressSummary
{
    fn from(
        (theme, frame, include_elapsed, completed, total, compiled_crates, active_banner, steps): (
            Theme,
            usize,
            bool,
            usize,
            usize,
            u32,
            Option<(&'a str, Option<&'a str>, Duration)>,
            &'a [LiveStepRow],
        ),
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
        let fallback_status = if effective_total == 0 {
            "Preparing..."
        } else {
            "Working..."
        };
        let active_status = match active_label {
            None => theme.muted(fallback_status),
            Some(label) => {
                let mut out = if theme.color {
                    format!("{}{label}\x1b[0m", theme.palette.gold)
                } else {
                    label.to_owned()
                };
                if let Some(detail) = active_detail {
                    let banner = active_elapsed.is_some();
                    let sep = if include_elapsed && banner { " " } else { "  " };
                    let text = if banner && theme.color {
                        let fg = theme.palette.fg;
                        format!("\x1b[38;2;{};{};{}m{detail}\x1b[0m", fg.0, fg.1, fg.2)
                    } else if banner {
                        detail.to_owned()
                    } else {
                        theme.muted(detail)
                    };
                    out.push_str(&format!("{sep}{text}"));
                }
                if include_elapsed && let Some(dur) = active_elapsed {
                    let secs = dur.as_secs();
                    let elapsed = if secs < 60 {
                        format!("{secs}s")
                    } else {
                        format!("{}m {:02}s", secs / 60, secs % 60)
                    };
                    out.push_str(&format!("  {}", theme.muted(&elapsed)));
                }
                out
            }
        };
        Self {
            theme,
            frame,
            completed,
            effective_total,
            compiled_crates,
            progress_permille,
            fallback_status,
            active_status,
            effective_steps,
        }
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
        let progress = LiveProgressSummary::from((
            theme,
            self.frame,
            false,
            self.completed,
            self.total,
            self.compiled_crates,
            self.active_banner,
            self.steps,
        ));

        let title_styled = theme.bold(&format!(" vmux {} ", self.command));
        let secs = self.session_elapsed.as_secs();
        let elapsed = if secs < 60 {
            format!("{secs}s")
        } else {
            format!("{}m {:02}s", secs / 60, secs % 60)
        };
        let right_styled = theme.muted(&format!(" Ctrl+O expand · {elapsed} "));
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

        let mut rows = Vec::<String>::from(LiveHeaderRenderer {
            mode: self.mode,
            frame: self.frame,
            branch: self.branch,
            profile: self.profile,
            free_bytes: self.free_bytes,
            progress: &progress,
            inner,
        });

        if let Some(latest) = self.recent_logs.last() {
            rows.push(format!("{} {}", theme.muted("›"), theme.muted(latest)));
        }

        let mut out = Vec::with_capacity(rows.len() + 2);
        out.push(format!("{:.width$}", TextMeasure(&top)));
        for row in rows {
            let fitted = format!("{:.inner$}", TextMeasure(&row));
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
    progress: &'a LiveProgressSummary,
    inner: usize,
}

impl From<LiveHeaderRenderer<'_>> for Vec<String> {
    fn from(header: LiveHeaderRenderer<'_>) -> Self {
        let theme = TerminalModeOps(header.mode).theme();
        let p = theme.palette;
        let bar_width = if header.inner >= 74 { 18 } else { 14 };
        let bar = format!("{:bar_width$}", header.progress);
        let pct_meta = match header
            .progress
            .progress_permille
            .map(|v| usize::from(v) / 10)
        {
            Some(pct) if header.progress.compiled_crates > 0 => format!(
                " {pct:>3}% {}/{} · {} crates",
                header.progress.completed,
                header.progress.effective_total,
                header.progress.compiled_crates
            ),
            Some(pct) => format!(
                " {pct:>3}% {}/{}",
                header.progress.completed, header.progress.effective_total
            ),
            None => format!(" {}", header.progress.fallback_status),
        };
        let spin = theme.primary(FrameSpinner(header.frame).into());
        let left_r1 = format!(
            "{} {bar}{} {spin}",
            theme.muted("Build:  "),
            theme.muted(&pct_meta)
        );
        let left_r2 = format!(
            "{} {}",
            theme.muted("Status: "),
            header.progress.active_status
        );

        let mut rows = Vec::new();
        if header.inner >= 74 {
            let branch = header.branch.unwrap_or("current");
            let branch_styled = if theme.color {
                format!("\x1b[38;2;{};{};{}m{branch}\x1b[0m", p.fg.0, p.fg.1, p.fg.2)
            } else {
                branch.to_owned()
            };
            let right_r1 = format!("{} {branch_styled}", theme.muted("Branch: "));
            let mut prof = header.profile.unwrap_or("dev").to_string();
            if let Some(free) = header.free_bytes {
                prof.push_str(&format!(" · {:.0} GiB", f64::from(ByteSize(free))));
            }
            let right_r2 = format!("{} {}", theme.muted("Profile:"), theme.muted(&prof));
            let max_right = TextMeasure(&right_r1)
                .display_width()
                .max(TextMeasure(&right_r2).display_width());
            let right_w = max_right.min(header.inner.saturating_sub(54).max(20));
            let col1_w = header.inner.saturating_sub(right_w + 2);
            for (left, right) in [(left_r1, right_r1), (left_r2, right_r2)] {
                let fitted_left = format!("{:.col1_w$}", TextMeasure(&left));
                let fitted_right = format!("{:.right_w$}", TextMeasure(&right));
                let pad = col1_w.saturating_sub(TextMeasure(&fitted_left).display_width());
                rows.push(format!("{fitted_left}{}  {fitted_right}", " ".repeat(pad)));
            }
        } else {
            rows.push(left_r1);
            rows.push(left_r2);
        }
        rows
    }
}
