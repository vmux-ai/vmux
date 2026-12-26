use std::time::Duration;

use super::TerminalMode;
use super::live_panes::{LiveStatusBars, LogsPaneRenderer, PipelineStepsRenderer};
use super::progress::{LiveProgressSummary, LiveStepRow};
use crate::tui_theme::{SplitLayout, ThemeFrame, ThemePaneBox, ThemeSurface};

pub(crate) struct ExpandedLiveView<'a> {
    pub(crate) mode: TerminalMode,
    pub(crate) cols: u16,
    pub(crate) rows: u16,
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
    pub(crate) logs: &'a [String],
    pub(crate) log_state: (usize, bool),
    pub(crate) layout_state: (bool, bool, bool, usize, bool),
}

impl ExpandedLiveView<'_> {
    pub(crate) fn render(&self) -> String {
        let width = usize::from(self.cols).max(52);
        let height = usize::from(self.rows).max(14);
        let (log_scroll, follow_logs) = self.log_state;
        let (sidebar_open, zoomed, focus_logs, step_scroll, embedded_page) = self.layout_state;
        let progress = LiveProgressSummary::new(
            self.completed,
            self.total,
            self.compiled_crates,
            self.active_banner,
            self.steps,
        );
        let (side_w, _) = SplitLayout {
            total_width: width,
            sidebar_open: sidebar_open && !zoomed && !embedded_page,
            ratio_pct: 32,
            min_side: 28,
            max_side: 42,
        }
        .widths();
        let session = (self.command, self.branch, self.session_elapsed);
        let main_pane = ExpandedMainPane {
            mode: self.mode,
            progress: &progress,
            logs: self.logs,
        };
        let composed = if zoomed && !focus_logs {
            main_pane.build_zoomed_pipeline(
                (width, height, self.frame),
                session,
                (step_scroll, follow_logs, embedded_page),
            )
        } else if side_w > 0 {
            let main_w = width.saturating_sub(side_w);
            let side = ExpandedSidebar {
                mode: self.mode,
                progress: &progress,
            }
            .build(
                (side_w, height, self.frame),
                (
                    self.command,
                    self.branch,
                    self.profile,
                    self.free_bytes,
                    self.session_elapsed,
                ),
                (!focus_logs, step_scroll),
            );
            let main = main_pane.build_main(
                (main_w, height),
                session,
                (log_scroll, follow_logs, focus_logs, false, false),
            );
            ThemePaneBox::join_columns(&[side, main], "")
        } else if zoomed || (!embedded_page && !sidebar_open) {
            main_pane.build_main(
                (width, height),
                session,
                (log_scroll, follow_logs, true, zoomed, embedded_page),
            )
        } else {
            ExpandedPageView {
                mode: self.mode,
                progress: &progress,
                logs: self.logs,
            }
            .build(
                (width, height, self.frame),
                session,
                (log_scroll, follow_logs, focus_logs, step_scroll),
            )
        };
        composed
            .into_iter()
            .take(height)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

struct ExpandedSidebar<'a> {
    mode: TerminalMode,
    progress: &'a LiveProgressSummary<'a>,
}

impl ExpandedSidebar<'_> {
    fn build(
        &self,
        dims: (usize, usize, usize),
        meta_info: (&str, Option<&str>, Option<&str>, Option<u64>, Duration),
        focus_state: (bool, usize),
    ) -> Vec<String> {
        let (width, height, frame) = dims;
        let (command, branch, profile, free_bytes, session_elapsed) = meta_info;
        let (focused, step_scroll) = focus_state;
        let theme = super::TerminalModeOps(self.mode).theme();
        let inner = width.saturating_sub(1);
        let mut rows =
            vec![ThemeFrame(theme).space_header_row(branch.unwrap_or("current"), false, inner)];
        let mut meta = format!("{command} · {}", profile.unwrap_or("dev"));
        if let Some(free) = free_bytes {
            meta.push_str(&format!(" · {:.0} GiB", super::ByteSize(free).gib()));
        }
        rows.push(format!("   {}", theme.muted(&meta)));
        rows.push(String::new());
        rows.push(format!(" {}", theme.muted("PROGRESS")));
        let bar_width = inner.saturating_sub(4).clamp(12, 24);
        let bar = self.progress.render_bar(self.mode, bar_width, frame);
        rows.push(format!(" {bar}"));
        let elapsed = super::bars::DurationFormat(session_elapsed).elapsed();
        let stats = match self.progress.percent() {
            Some(pct) if self.progress.compiled_crates > 0 => format!(
                " {pct:>3}% · {}/{} · {} crates · {elapsed}",
                self.progress.completed,
                self.progress.effective_total,
                self.progress.compiled_crates
            ),
            Some(pct) => format!(
                " {pct:>3}% · {}/{} · {elapsed}",
                self.progress.completed, self.progress.effective_total
            ),
            None => format!(" {} · {elapsed}", self.progress.fallback_status()),
        };
        rows.push(theme.muted(&stats));
        rows.push(String::new());
        let head = if focused {
            theme.fg_bold(theme.palette().gold, "PIPELINE")
        } else {
            theme.primary("PIPELINE")
        };
        let badge = if self.progress.effective_total > 0 {
            theme.muted(&format!(
                " {}/{}",
                self.progress.completed, self.progress.effective_total
            ))
        } else {
            String::new()
        };
        rows.push(format!(" {head}{badge}"));
        let max_steps = height.saturating_sub(rows.len()).max(1);
        PipelineStepsRenderer {
            theme,
            frame,
            steps: &self.progress.effective_steps,
        }
        .push_rows(&mut rows, inner, max_steps, focused.then_some(step_scroll));
        ThemeFrame(theme).sidebar_column(&rows, width, height, focused)
    }
}

struct ExpandedMainPane<'a> {
    mode: TerminalMode,
    progress: &'a LiveProgressSummary<'a>,
    logs: &'a [String],
}

impl ExpandedMainPane<'_> {
    fn build_zoomed_pipeline(
        &self,
        dims: (usize, usize, usize),
        session: (&str, Option<&str>, Duration),
        view: (usize, bool, bool),
    ) -> Vec<String> {
        let (width, height, frame) = dims;
        let (command, branch, session_elapsed) = session;
        let (step_scroll, follow_logs, embedded_page) = view;
        let theme = super::TerminalModeOps(self.mode).theme();
        let pane_h = height.saturating_sub(1).max(4);
        let mut rows = Vec::new();
        PipelineStepsRenderer {
            theme,
            frame,
            steps: &self.progress.effective_steps,
        }
        .push_rows(
            &mut rows,
            width.saturating_sub(2),
            pane_h.saturating_sub(2),
            Some(step_scroll),
        );
        let mut out = ThemePaneBox(theme).rows("Pipeline", "ZOOM", true, width, pane_h, &rows);
        out.push(LiveStatusBars { theme, width }.bottom_bar(
            command,
            branch,
            session_elapsed,
            self.progress,
            follow_logs,
            true,
            embedded_page,
        ));
        out
    }

    fn build_main(
        &self,
        dims: (usize, usize),
        session: (&str, Option<&str>, Duration),
        view: (usize, bool, bool, bool, bool),
    ) -> Vec<String> {
        let (width, height) = dims;
        let (command, branch, session_elapsed) = session;
        let (log_scroll, follow_logs, focused, zoomed, embedded_page) = view;
        let theme = super::TerminalModeOps(self.mode).theme();
        let bars = LiveStatusBars { theme, width };
        let status_line =
            ThemeSurface(theme).canvas_row(&bars.active_status_line(self.progress), width);
        let pane_h = height.saturating_sub(2).max(4);
        let log_box = LogsPaneRenderer {
            mode: self.mode,
            logs: self.logs,
        }
        .build(width, pane_h, log_scroll, follow_logs, focused);
        let footer = bars.bottom_bar(
            command,
            branch,
            session_elapsed,
            self.progress,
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
}

struct ExpandedPageView<'a> {
    mode: TerminalMode,
    progress: &'a LiveProgressSummary<'a>,
    logs: &'a [String],
}

impl ExpandedPageView<'_> {
    fn build(
        &self,
        dims: (usize, usize, usize),
        session: (&str, Option<&str>, Duration),
        view: (usize, bool, bool, usize),
    ) -> Vec<String> {
        let (width, height, frame) = dims;
        let (command, branch, session_elapsed) = session;
        let (log_scroll, follow_logs, focus_logs, step_scroll) = view;
        let theme = super::TerminalModeOps(self.mode).theme();
        let bars = LiveStatusBars { theme, width };
        let bar = self.progress.render_bar(self.mode, 16, frame);
        let summary_text = match self.progress.percent() {
            Some(pct) if self.progress.compiled_crates > 0 => format!(
                "{pct}% {}/{} · {} crates",
                self.progress.completed,
                self.progress.effective_total,
                self.progress.compiled_crates
            ),
            Some(pct) => format!(
                "{pct}% {}/{}",
                self.progress.completed, self.progress.effective_total
            ),
            None => self.progress.fallback_status().to_owned(),
        };
        let head = ThemeSurface(theme).canvas_row(
            &format!(
                " {} {}  {bar} {}",
                theme.bold(&format!("vmux {command}")),
                theme.muted(branch.unwrap_or("current")),
                theme.muted(&summary_text)
            ),
            width,
        );
        let status = ThemeSurface(theme).canvas_row(&bars.active_status_line(self.progress), width);
        let rem = height.saturating_sub(3);
        let steps_renderer = PipelineStepsRenderer {
            theme,
            frame,
            steps: &self.progress.effective_steps,
        };
        let logs_renderer = LogsPaneRenderer {
            mode: self.mode,
            logs: self.logs,
        };
        let body = if width >= 88 {
            let left_w = ((width * 36) / 100).clamp(30, 44);
            let right_w = width.saturating_sub(left_w);
            let mut step_rows = Vec::new();
            steps_renderer.push_rows(
                &mut step_rows,
                left_w.saturating_sub(2),
                rem.saturating_sub(2),
                (!focus_logs).then_some(step_scroll),
            );
            let left =
                ThemePaneBox(theme).rows("Pipeline", "", !focus_logs, left_w, rem, &step_rows);
            let right = logs_renderer.build(right_w, rem, log_scroll, follow_logs, focus_logs);
            ThemePaneBox::join_columns(&[left, right], "")
        } else {
            let step_h = (rem / 3).clamp(4, 9);
            let log_h = rem.saturating_sub(step_h).max(4);
            let mut step_rows = Vec::new();
            steps_renderer.push_rows(
                &mut step_rows,
                width.saturating_sub(2),
                step_h.saturating_sub(2),
                (!focus_logs).then_some(step_scroll),
            );
            let mut stacked =
                ThemePaneBox(theme).rows("Pipeline", "", !focus_logs, width, step_h, &step_rows);
            stacked.extend(logs_renderer.build(width, log_h, log_scroll, follow_logs, focus_logs));
            stacked
        };
        let mut out = vec![head, status];
        out.extend(body);
        out.push(bars.bottom_bar(
            command,
            branch,
            session_elapsed,
            self.progress,
            follow_logs,
            false,
            true,
        ));
        out
    }
}
