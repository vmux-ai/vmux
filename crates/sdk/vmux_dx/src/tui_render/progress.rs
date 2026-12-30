use std::fmt;
use std::time::Duration;

use super::bars::{ByteSize, DurationFormat, FrameSpinner};
use super::{Mascot, TerminalMode};
use crate::tui_theme::{Rgb, TextMeasure, Theme, ThemeSurface};

pub(crate) struct ProgressRenderer(pub(crate) String);

impl From<(TerminalMode, usize, usize, &str)> for ProgressRenderer {
    fn from((mode, completed, total, step_name): (TerminalMode, usize, usize, &str)) -> Self {
        let theme = Theme::from(mode);
        let badge = if total > 0 {
            let current = (completed + 1).min(total);
            ThemeSurface::Primary(theme, &format!("[{current}/{total}]")).to_string()
        } else {
            ThemeSurface::Primary(theme, "▸").to_string()
        };
        let quip: &str = Mascot::from(step_name).into();
        Self(format!(
            "{}\n{}  {badge} {}  {}\n",
            ThemeSurface::Muted(theme, "│"),
            ThemeSurface::Muted(theme, "├"),
            ThemeSurface::Bold(theme, step_name),
            ThemeSurface::Muted(theme, quip)
        ))
    }
}

impl From<(TerminalMode, &str, Duration)> for ProgressRenderer {
    fn from((mode, step_name, elapsed): (TerminalMode, &str, Duration)) -> Self {
        let theme = Theme::from(mode);
        let red = theme.palette.red;
        let (node, styled_name) = if theme.color {
            (format!("{red}✗\x1b[0m"), format!("{red}{step_name}\x1b[0m"))
        } else {
            ("✗".to_owned(), step_name.to_owned())
        };
        let timer = ThemeSurface::Muted(theme, &DurationFormat(elapsed).to_string()).to_string();
        Self(format!(
            "{}  {node} {styled_name}  {timer}\n",
            ThemeSurface::Muted(theme, "│")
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
                f.write_str(&ThemeSurface::Muted(self.theme, "░").to_string())?;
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
            None => ThemeSurface::Muted(theme, fallback_status).to_string(),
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
                        ThemeSurface::Muted(theme, detail).to_string()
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
                    out.push_str(&format!("  {}", ThemeSurface::Muted(theme, &elapsed)));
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

impl From<&LiveBoxRenderer<'_>> for String {
    fn from(renderer: &LiveBoxRenderer<'_>) -> Self {
        let theme = Theme::from(renderer.mode);
        let width = usize::from(renderer.mode.width).clamp(52, 108);
        let inner = width.saturating_sub(4);
        let progress = LiveProgressSummary::from((
            theme,
            renderer.frame,
            false,
            renderer.completed,
            renderer.total,
            renderer.compiled_crates,
            renderer.active_banner,
            renderer.steps,
        ));

        let title_text = format!(" vmux {} ", renderer.command);
        let title_styled = ThemeSurface::Bold(theme, &title_text).to_string();
        let secs = renderer.session_elapsed.as_secs();
        let elapsed = if secs < 60 {
            format!("{secs}s")
        } else {
            format!("{}m {:02}s", secs / 60, secs % 60)
        };
        let right_text = format!(" Ctrl+O expand · {elapsed} ");
        let right_styled = ThemeSurface::Muted(theme, &right_text).to_string();
        let used =
            4 + usize::from(TextMeasure(&title_styled)) + usize::from(TextMeasure(&right_styled));
        let fill = width.saturating_sub(used).max(1);
        let fill_rule = "─".repeat(fill);
        let top = format!(
            "{}{title_styled}{}{right_styled}{}",
            ThemeSurface::Muted(theme, "╭─"),
            ThemeSurface::Muted(theme, &fill_rule),
            ThemeSurface::Muted(theme, "─╮"),
        );

        let mut rows = Vec::<Self>::from(LiveHeaderRenderer {
            mode: renderer.mode,
            frame: renderer.frame,
            branch: renderer.branch,
            profile: renderer.profile,
            free_bytes: renderer.free_bytes,
            progress: &progress,
            inner,
        });

        if let Some(latest) = renderer.recent_logs.last() {
            rows.push(format!(
                "{} {}",
                ThemeSurface::Muted(theme, "›"),
                ThemeSurface::Muted(theme, latest)
            ));
        }

        let mut out = Vec::with_capacity(rows.len() + 2);
        out.push(format!("{:.width$}", TextMeasure(&top)));
        for row in rows {
            let fitted = format!("{:.inner$}", TextMeasure(&row));
            let pad = inner.saturating_sub(usize::from(TextMeasure(&fitted)));
            out.push(format!(
                "{} {fitted}{} {}",
                ThemeSurface::Muted(theme, "│"),
                " ".repeat(pad),
                ThemeSurface::Muted(theme, "│")
            ));
        }
        let bottom = format!("╰{}╯", "─".repeat(width.saturating_sub(2)));
        out.push(ThemeSurface::Muted(theme, &bottom).to_string());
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
        let theme = Theme::from(header.mode);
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
        let spin = ThemeSurface::Primary(theme, FrameSpinner(header.frame).into()).to_string();
        let left_r1 = format!(
            "{} {bar}{} {spin}",
            ThemeSurface::Muted(theme, "Build:  "),
            ThemeSurface::Muted(theme, &pct_meta)
        );
        let left_r2 = format!(
            "{} {}",
            ThemeSurface::Muted(theme, "Status: "),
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
            let right_r1 = format!("{} {branch_styled}", ThemeSurface::Muted(theme, "Branch: "));
            let mut prof = header.profile.unwrap_or("dev").to_string();
            if let Some(free) = header.free_bytes {
                prof.push_str(&format!(" · {:.0} GiB", f64::from(ByteSize(free))));
            }
            let right_r2 = format!(
                "{} {}",
                ThemeSurface::Muted(theme, "Profile:"),
                ThemeSurface::Muted(theme, &prof)
            );
            let max_right =
                usize::from(TextMeasure(&right_r1)).max(usize::from(TextMeasure(&right_r2)));
            let right_w = max_right.min(header.inner.saturating_sub(54).max(20));
            let col1_w = header.inner.saturating_sub(right_w + 2);
            for (left, right) in [(left_r1, right_r1), (left_r2, right_r2)] {
                let fitted_left = format!("{:.col1_w$}", TextMeasure(&left));
                let fitted_right = format!("{:.right_w$}", TextMeasure(&right));
                let pad = col1_w.saturating_sub(usize::from(TextMeasure(&fitted_left)));
                rows.push(format!("{fitted_left}{}  {fitted_right}", " ".repeat(pad)));
            }
        } else {
            rows.push(left_r1);
            rows.push(left_r2);
        }
        rows
    }
}
