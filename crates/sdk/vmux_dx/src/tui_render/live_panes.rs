use std::time::Duration;

use vmux_api::VmuxRoute;

use super::TerminalMode;
use super::bars::{DurationFormat, FrameSpinner};
use super::progress::{LiveProgressSummary, LiveStepRow, LiveStepState};
use crate::tui_theme::{Rgb, TextMeasure, Theme, ThemePaneBox, ThemeSurface};

pub(super) struct PipelineStepsRenderer<'a> {
    pub(super) theme: Theme,
    pub(super) frame: usize,
    pub(super) steps: &'a [LiveStepRow],
    pub(super) inner: usize,
    pub(super) max_steps: usize,
    pub(super) manual_scroll: Option<usize>,
}

impl From<PipelineStepsRenderer<'_>> for Vec<String> {
    fn from(r: PipelineStepsRenderer<'_>) -> Self {
        let mut rows = Vec::new();
        if r.steps.is_empty() {
            return rows;
        }
        let (theme, p) = (r.theme, r.theme.palette);
        let style_state = |state: LiveStepState, text: &str| match state {
            LiveStepState::Done if theme.color => format!("{}{text}\x1b[0m", p.green),
            LiveStepState::Done => text.to_owned(),
            LiveStepState::Running => ThemeSurface::Primary(theme, text).to_string(),
            LiveStepState::Failed if theme.color => {
                format!(
                    "\x1b[38;2;{};{};{}m{text}\x1b[0m",
                    p.red.0, p.red.1, p.red.2
                )
            }
            LiveStepState::Failed => text.to_owned(),
            LiveStepState::Pending => ThemeSurface::Muted(theme, text).to_string(),
        };
        let spaced = r.steps.len().saturating_mul(2).saturating_sub(1) <= r.max_steps;
        let visible = if spaced { r.steps.len() } else { r.max_steps };
        let max_start = r.steps.len().saturating_sub(visible);
        let start = match r.manual_scroll {
            Some(offset) => offset.min(max_start),
            None if r.steps.len() > visible => r
                .steps
                .iter()
                .position(|(_, st, _, _)| *st == LiveStepState::Running)
                .unwrap_or(0)
                .saturating_sub(visible / 2)
                .min(max_start),
            None => 0,
        };
        let end = (start + visible).min(r.steps.len());
        for (offset, (name, state, dur, _)) in r.steps[start..end].iter().enumerate() {
            let step_num = start + offset + 1;
            let last = step_num == r.steps.len();
            let (glyph, label) = match state {
                LiveStepState::Done => (
                    style_state(*state, "✓"),
                    ThemeSurface::Muted(theme, name).to_string(),
                ),
                LiveStepState::Running => (
                    ThemeSurface::Primary(theme, FrameSpinner(r.frame).into()).to_string(),
                    ThemeSurface::Bold(theme, name).to_string(),
                ),
                LiveStepState::Failed => (style_state(*state, "✗"), style_state(*state, name)),
                LiveStepState::Pending => (
                    ThemeSurface::Muted(theme, "○").to_string(),
                    ThemeSurface::Muted(theme, name).to_string(),
                ),
            };
            let rail = if spaced {
                String::new()
            } else {
                let ch = match (step_num == 1, last) {
                    (true, false) => "┌",
                    (_, true) => "└",
                    _ => "├",
                };
                format!("{} ", style_state(*state, ch))
            };
            let left = format!(
                " {rail}{glyph} {} {label}",
                ThemeSurface::Muted(theme, &format!("{step_num:02}"))
            );
            let timer = dur
                .map(|d| ThemeSurface::Muted(theme, &DurationFormat(d).to_string()).to_string())
                .unwrap_or_default();
            let line = if timer.is_empty() {
                left
            } else {
                let tw = usize::from(TextMeasure(&timer));
                let budget = r.inner.saturating_sub(tw + 2);
                let fitted = format!("{:.budget$}", TextMeasure(&left));
                let pad = r
                    .inner
                    .saturating_sub(usize::from(TextMeasure(&fitted)) + tw + 1);
                format!("{fitted}{}{timer}", " ".repeat(pad))
            };
            if *state == LiveStepState::Running {
                let trimmed = format!("{:.*}", r.inner, TextMeasure(&line));
                let pad = r.inner.saturating_sub(usize::from(TextMeasure(&trimmed)));
                if theme.color {
                    let bg = format!("\x1b[48;2;{};{};{}m", p.surface.0, p.surface.1, p.surface.2);
                    let body = trimmed.replace("\x1b[0m", &format!("\x1b[0m{bg}"));
                    rows.push(format!("{bg}{body}{}\x1b[0m", " ".repeat(pad)));
                } else {
                    rows.push(format!("{trimmed}{}", " ".repeat(pad)));
                }
            } else {
                rows.push(line);
            }
            if spaced && !last {
                rows.push(format!(" {}", style_state(*state, "│")));
            }
        }
        rows
    }
}

pub(super) struct LiveStatusBars<'a> {
    pub(super) theme: Theme,
    pub(super) width: usize,
    pub(super) command: &'a str,
    pub(super) branch: Option<&'a str>,
    pub(super) session_elapsed: Duration,
    pub(super) progress: &'a LiveProgressSummary,
    pub(super) follow_logs: bool,
    pub(super) zoomed: bool,
    pub(super) embedded_page: bool,
}

impl From<LiveStatusBars<'_>> for String {
    fn from(bars: LiveStatusBars<'_>) -> Self {
        let (theme, p) = (bars.theme, bars.theme.palette);
        let bg_row = |color: Rgb, text: &str| {
            let trimmed = format!("{:.*}", bars.width, TextMeasure(text));
            let pad = bars
                .width
                .saturating_sub(usize::from(TextMeasure(&trimmed)));
            if theme.color {
                let bg = format!("\x1b[48;2;{};{};{}m", color.0, color.1, color.2);
                let body = trimmed.replace("\x1b[0m", &format!("\x1b[0m{bg}"));
                format!("{bg}{body}{}\x1b[0m", " ".repeat(pad))
            } else {
                format!("{trimmed}{}", " ".repeat(pad))
            }
        };
        let secs = bars.session_elapsed.as_secs();
        let elapsed = if secs < 60 {
            format!("{secs}s")
        } else {
            format!("{}m {:02}s", secs / 60, secs % 60)
        };
        let follow_label = if bars.follow_logs { "pause" } else { "follow" };
        let zoom_tag = if bars.zoomed { " · ZOOM" } else { "" };
        if bars.embedded_page {
            let zoom_styled = if theme.color {
                format!("{}{zoom_tag}\x1b[0m", p.gold)
            } else {
                zoom_tag.to_owned()
            };
            let text = format!(
                " {}{}  {}  {}  {}  {}  {}",
                ThemeSurface::Muted(theme, &elapsed),
                zoom_styled,
                ThemeSurface::Muted(theme, "^O collapse"),
                ThemeSurface::Muted(theme, "z zoom"),
                ThemeSurface::Muted(theme, "Tab pane"),
                ThemeSurface::Muted(theme, "↑↓ scroll"),
                ThemeSurface::Muted(theme, &format!("f {follow_label}")),
            );
            return bg_row(p.bg, &text);
        }
        let fg_bg = |fg: Rgb, bg: Rgb, text: &str| {
            if theme.color {
                format!(
                    "\x1b[38;2;{};{};{};48;2;{};{};{}m{text}\x1b[0m",
                    fg.0, fg.1, fg.2, bg.0, bg.1, bg.2
                )
            } else {
                text.to_owned()
            }
        };
        let mode_label = format!(" ● {} ", bars.command);
        let url = format!(
            "{}{}/{}",
            VmuxRoute::SCHEME_PREFIX,
            bars.command,
            bars.branch.unwrap_or("current")
        );
        let mid = format!(" {url}{zoom_tag} · ^O close · s/z/Tab · ↑↓ · f {follow_label} ");
        let badge = match bars.progress.progress_permille.map(|v| usize::from(v) / 10) {
            Some(pct) => format!(
                " {pct}% {}/{} · {elapsed} ",
                bars.progress.completed, bars.progress.effective_total
            ),
            None => format!(" {elapsed} "),
        };
        let mode_head = if theme.color {
            format!(
                "\x1b[1;38;2;{};{};{};48;2;{};{};{}m{mode_label}\x1b[0m",
                p.bg.0, p.bg.1, p.bg.2, p.primary.0, p.primary.1, p.primary.2
            )
        } else {
            mode_label
        };
        let seg1 = format!("{mode_head}{}", fg_bg(p.primary, p.surface, "\u{e0b0}"));
        let seg2 = format!(
            "{}{}",
            fg_bg(p.fg, p.surface, &mid),
            fg_bg(p.surface, p.header, "\u{e0b0}")
        );
        let right = format!(
            "{}{}",
            fg_bg(p.surface, p.header, "\u{e0b2}"),
            fg_bg(p.fg, p.surface, &badge)
        );
        let right_w = usize::from(TextMeasure(&right));
        let left_budget = bars.width.saturating_sub(right_w);
        let left_raw = format!("{seg1}{seg2}");
        let left = format!("{:.left_budget$}", TextMeasure(&left_raw));
        let pad = left_budget.saturating_sub(usize::from(TextMeasure(&left)));
        bg_row(p.header, &format!("{left}{}{right}", " ".repeat(pad)))
    }
}

pub(super) struct LogsPaneRenderer<'a> {
    pub(super) mode: TerminalMode,
    pub(super) logs: &'a [String],
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) log_scroll: usize,
    pub(super) follow_logs: bool,
    pub(super) focused: bool,
}

impl From<LogsPaneRenderer<'_>> for Vec<String> {
    fn from(renderer: LogsPaneRenderer<'_>) -> Self {
        let theme = Theme::from(renderer.mode);
        let p = theme.palette;
        let visible = renderer.height.saturating_sub(2).max(1);
        let max_start = renderer.logs.len().saturating_sub(visible);
        let start = if renderer.follow_logs {
            max_start
        } else {
            renderer.log_scroll.min(max_start)
        };
        let end = (start + visible).min(renderer.logs.len());
        let badge = if renderer.follow_logs {
            "FOLLOW"
        } else {
            "PAUSED"
        };
        let title = if renderer.logs.is_empty() {
            "Logs".to_owned()
        } else {
            format!("Logs ({}-{} / {})", start + 1, end, renderer.logs.len())
        };
        let mut rows = Vec::with_capacity(visible);
        if renderer.logs.is_empty() {
            rows.push(format!(
                " {}",
                ThemeSurface::Muted(theme, "Waiting for build output...")
            ));
        } else {
            for line in &renderer.logs[start..end] {
                let styled = if line.contains("error") || line.starts_with('!') {
                    if theme.color {
                        format!(
                            "\x1b[38;2;{};{};{}m{line}\x1b[0m",
                            p.red.0, p.red.1, p.red.2
                        )
                    } else {
                        line.clone()
                    }
                } else if line.contains("warning") {
                    if theme.color {
                        format!("{}{line}\x1b[0m", p.gold)
                    } else {
                        line.clone()
                    }
                } else if theme.color {
                    format!("\x1b[38;2;{};{};{}m{line}\x1b[0m", p.fg.0, p.fg.1, p.fg.2)
                } else {
                    line.clone()
                };
                rows.push(format!(" {styled}"));
            }
        }
        Self::from(ThemePaneBox {
            theme,
            title: &title,
            badge,
            focused: renderer.focused,
            width: renderer.width,
            height: renderer.height,
            rows: &rows,
        })
    }
}
