use std::time::Duration;

use super::TerminalMode;
use super::progress::{LiveProgressSummary, LiveStepRow, LiveStepState};
use crate::tui_theme::{TextMeasure, Theme, ThemeFrame, ThemePaneBox, ThemeSurface};

pub(super) struct PipelineStepsRenderer<'a> {
    pub(super) theme: Theme,
    pub(super) frame: usize,
    pub(super) steps: &'a [LiveStepRow],
}

impl PipelineStepsRenderer<'_> {
    pub(super) fn push_rows(
        &self,
        rows: &mut Vec<String>,
        inner: usize,
        max_steps: usize,
        manual_scroll: Option<usize>,
    ) {
        if self.steps.is_empty() {
            return;
        }
        let spaced = self.steps.len().saturating_mul(2).saturating_sub(1) <= max_steps;
        let visible = if spaced { self.steps.len() } else { max_steps };
        let max_start = self.steps.len().saturating_sub(visible);
        let start = match manual_scroll {
            Some(offset) => offset.min(max_start),
            None if self.steps.len() > visible => self
                .steps
                .iter()
                .position(|(_, st, _, _)| *st == LiveStepState::Running)
                .unwrap_or(0)
                .saturating_sub(visible / 2)
                .min(max_start),
            None => 0,
        };
        let end = (start + visible).min(self.steps.len());
        for (offset, (name, state, dur, _)) in self.steps[start..end].iter().enumerate() {
            let step_num = start + offset + 1;
            let last = step_num == self.steps.len();
            let (glyph, label) = match state {
                LiveStepState::Done => (self.theme.green("✓"), self.theme.muted(name)),
                LiveStepState::Running => (
                    self.theme
                        .primary(super::bars::FrameSpinner(self.frame).glyph()),
                    self.theme.bold(name),
                ),
                LiveStepState::Failed => (self.theme.red("✗"), self.theme.red(name)),
                LiveStepState::Pending => (self.theme.muted("○"), self.theme.muted(name)),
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
                format!("{} ", self.style_state(*state, ch))
            };
            let left = format!(
                " {rail}{glyph} {} {label}",
                self.theme.muted(&format!("{step_num:02}"))
            );
            let timer = dur
                .map(|d| self.theme.muted(&super::bars::DurationFormat(d).short()))
                .unwrap_or_default();
            let line = if timer.is_empty() {
                left
            } else {
                let tw = TextMeasure(&timer).display_width();
                let fitted = TextMeasure(&left).truncate_ellipsis(inner.saturating_sub(tw + 2));
                let pad = inner.saturating_sub(TextMeasure(&fitted).display_width() + tw + 1);
                format!("{fitted}{}{timer}", " ".repeat(pad))
            };
            rows.push(if *state == LiveStepState::Running {
                ThemeSurface(self.theme).surface_row(&line, inner)
            } else {
                line
            });
            if spaced && !last {
                rows.push(format!(" {}", self.style_state(*state, "│")));
            }
        }
    }

    fn style_state(&self, state: LiveStepState, text: &str) -> String {
        match state {
            LiveStepState::Done => self.theme.green(text),
            LiveStepState::Running => self.theme.primary(text),
            LiveStepState::Failed => self.theme.red(text),
            LiveStepState::Pending => self.theme.muted(text),
        }
    }
}

pub(super) struct LiveStatusBars {
    pub(super) theme: Theme,
    pub(super) width: usize,
}

impl LiveStatusBars {
    pub(super) fn bottom_bar(
        &self,
        command: &str,
        branch: Option<&str>,
        session_elapsed: Duration,
        progress: &LiveProgressSummary<'_>,
        follow_logs: bool,
        zoomed: bool,
        embedded_page: bool,
    ) -> String {
        let elapsed = super::bars::DurationFormat(session_elapsed).elapsed();
        let follow_label = if follow_logs { "pause" } else { "follow" };
        let zoom_tag = if zoomed { " · ZOOM" } else { "" };
        if embedded_page {
            let text = format!(
                " {}{}  {}  {}  {}  {}  {}",
                self.theme.muted(&elapsed),
                self.theme.gold(zoom_tag),
                self.theme.muted("^O collapse"),
                self.theme.muted("z zoom"),
                self.theme.muted("Tab pane"),
                self.theme.muted("↑↓ scroll"),
                self.theme.muted(&format!("f {follow_label}")),
            );
            return ThemeSurface(self.theme).canvas_row(&text, self.width);
        }
        let p = self.theme.palette();
        let url = format!("vmux://{command}/{}", branch.unwrap_or("current"));
        let mid = format!(" {url}{zoom_tag} · ^O close · s/z/Tab · ↑↓ · f {follow_label} ");
        let badge = match progress.percent() {
            Some(pct) => format!(
                " {pct}% {}/{} · {elapsed} ",
                progress.completed, progress.effective_total
            ),
            None => format!(" {elapsed} "),
        };
        ThemeFrame(self.theme).status_bar_row(
            p.primary,
            &format!(" ● {command} "),
            &mid,
            &badge,
            self.width,
        )
    }

    pub(super) fn active_status_line(&self, progress: &LiveProgressSummary<'_>) -> String {
        format!(" {}", progress.active_status_styled(self.theme, true))
    }
}

pub(super) struct LogsPaneRenderer<'a> {
    pub(super) mode: TerminalMode,
    pub(super) logs: &'a [String],
}

impl LogsPaneRenderer<'_> {
    pub(super) fn build(
        &self,
        width: usize,
        height: usize,
        log_scroll: usize,
        follow_logs: bool,
        focused: bool,
    ) -> Vec<String> {
        let theme = super::TerminalModeOps(self.mode).theme();
        let visible = height.saturating_sub(2).max(1);
        let max_start = self.logs.len().saturating_sub(visible);
        let start = if follow_logs {
            max_start
        } else {
            log_scroll.min(max_start)
        };
        let end = (start + visible).min(self.logs.len());
        let badge = if follow_logs { "FOLLOW" } else { "PAUSED" };
        let title = if self.logs.is_empty() {
            "Logs".to_owned()
        } else {
            format!("Logs ({}-{} / {})", start + 1, end, self.logs.len())
        };
        let mut rows = Vec::with_capacity(visible);
        if self.logs.is_empty() {
            rows.push(format!(" {}", theme.muted("Waiting for build output...")));
        } else {
            for line in &self.logs[start..end] {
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
        ThemePaneBox(theme).rows(&title, badge, focused, width, height, &rows)
    }
}
