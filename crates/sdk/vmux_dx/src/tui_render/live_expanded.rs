use std::time::Duration;

use vmux_tui_dom::Theme;

use super::TerminalMode;
use super::live_panes::{LiveStatusBars, LogsPaneRenderer, PipelineStepsRenderer};
use super::progress::{LiveStepRow, LiveStepState};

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
        let effective_steps = self.effective_step_rows();
        let effective_total = self.total.max(effective_steps.len());
        let (side_w, _) = Theme::desktop_split_widths(
            width,
            sidebar_open && !zoomed && !embedded_page,
            32,
            28,
            42,
        );
        let summary = (
            self.command,
            self.branch,
            self.session_elapsed,
            self.completed,
            effective_total,
        );
        let main_pane = ExpandedMainPane {
            mode: self.mode,
            steps: &effective_steps,
            logs: self.logs,
        };
        let composed = if zoomed && !focus_logs {
            main_pane.build_zoomed_pipeline(
                (width, height, self.frame),
                summary,
                (step_scroll, follow_logs, embedded_page),
            )
        } else if side_w > 0 {
            let main_w = width.saturating_sub(side_w);
            let side = ExpandedSidebar {
                mode: self.mode,
                steps: &effective_steps,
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
                (self.completed, effective_total, self.compiled_crates),
                (!focus_logs, step_scroll),
            );
            let main = main_pane.build_main(
                (main_w, height),
                summary,
                self.active_banner,
                (log_scroll, follow_logs, focus_logs, false, false),
            );
            Theme::join_columns(&[side, main], "")
        } else if zoomed || (!embedded_page && !sidebar_open) {
            main_pane.build_main(
                (width, height),
                summary,
                self.active_banner,
                (log_scroll, follow_logs, true, zoomed, embedded_page),
            )
        } else {
            ExpandedPageView {
                mode: self.mode,
                steps: &effective_steps,
                logs: self.logs,
            }
            .build(
                (width, height, self.frame),
                summary,
                self.active_banner,
                (log_scroll, follow_logs, focus_logs, step_scroll),
            )
        };
        composed
            .into_iter()
            .take(height)
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn effective_step_rows(&self) -> Vec<LiveStepRow> {
        if !self.steps.is_empty() {
            return self.steps.to_vec();
        }
        self.active_banner
            .map(|(banner, detail, dur)| {
                vec![(
                    banner.to_owned(),
                    LiveStepState::Running,
                    Some(dur),
                    detail.map(str::to_owned),
                )]
            })
            .unwrap_or_default()
    }
}

struct ExpandedSidebar<'a> {
    mode: TerminalMode,
    steps: &'a [LiveStepRow],
}

impl ExpandedSidebar<'_> {
    fn build(
        &self,
        dims: (usize, usize, usize),
        meta_info: (&str, Option<&str>, Option<&str>, Option<u64>, Duration),
        counts: (usize, usize, u32),
        focus_state: (bool, usize),
    ) -> Vec<String> {
        let (width, height, frame) = dims;
        let (command, branch, profile, free_bytes, session_elapsed) = meta_info;
        let (completed, total, compiled_crates) = counts;
        let (focused, step_scroll) = focus_state;
        let theme = super::TerminalModeOps(self.mode).theme();
        let inner = width.saturating_sub(1);
        let mut rows = vec![theme.space_header_row(branch.unwrap_or("current"), false, inner)];
        let mut meta = format!("{command} · {}", profile.unwrap_or("dev"));
        if let Some(free) = free_bytes {
            meta.push_str(&format!(" · {:.0} GiB", super::ByteSize(free).gib()));
        }
        rows.push(format!("   {}", theme.muted(&meta)));
        rows.push(String::new());
        rows.push(format!(" {}", theme.muted("PROGRESS")));
        let bar_width = inner.saturating_sub(4).clamp(12, 24);
        let progress_permille = Self::progress_permille(completed, total, compiled_crates);
        let bar = match progress_permille {
            Some(permille) => {
                super::BarRenderer(self.mode).gradient_bar_permille(permille, bar_width)
            }
            None => super::BarRenderer(self.mode).gradient_bar(completed, total, bar_width, frame),
        };
        rows.push(format!(" {bar}"));
        let elapsed = super::bars::DurationFormat(session_elapsed).elapsed();
        let stats = match progress_permille {
            Some(permille) if compiled_crates > 0 => {
                let pct = usize::from(permille) / 10;
                format!(" {pct:>3}% · {completed}/{total} · {compiled_crates} crates · {elapsed}")
            }
            Some(permille) => {
                let pct = usize::from(permille) / 10;
                format!(" {pct:>3}% · {completed}/{total} · {elapsed}")
            }
            None => format!(" Preparing... · {elapsed}"),
        };
        rows.push(theme.muted(&stats));
        rows.push(String::new());
        let head = if focused {
            theme.fg_bold(theme.palette().gold, "PIPELINE")
        } else {
            theme.primary("PIPELINE")
        };
        let badge = if total > 0 {
            theme.muted(&format!(" {completed}/{total}"))
        } else {
            String::new()
        };
        rows.push(format!(" {head}{badge}"));
        let max_steps = height.saturating_sub(rows.len()).max(1);
        PipelineStepsRenderer {
            theme,
            frame,
            steps: self.steps,
        }
        .push_rows(&mut rows, inner, max_steps, focused.then_some(step_scroll));
        theme.sidebar_column(&rows, width, height, focused)
    }

    fn progress_permille(completed: usize, total: usize, compiled_crates: u32) -> Option<u16> {
        if total == 0 {
            return None;
        }
        let clamped_done = completed.min(total);
        let base = (clamped_done * 1000) / total;
        let in_step = if clamped_done < total && compiled_crates > 0 {
            let crates = usize::try_from(compiled_crates).unwrap_or(usize::MAX);
            let slot = 1000 / total;
            let active_fraction = ((crates * 900) / (crates + 4)).min(900);
            (slot * active_fraction) / 1000
        } else {
            0
        };
        Some(u16::try_from((base + in_step).min(1000)).unwrap_or(1000))
    }
}

struct ExpandedMainPane<'a> {
    mode: TerminalMode,
    steps: &'a [LiveStepRow],
    logs: &'a [String],
}

impl ExpandedMainPane<'_> {
    fn build_zoomed_pipeline(
        &self,
        dims: (usize, usize, usize),
        summary: (&str, Option<&str>, Duration, usize, usize),
        view: (usize, bool, bool),
    ) -> Vec<String> {
        let (width, height, frame) = dims;
        let (command, branch, session_elapsed, completed, total) = summary;
        let (step_scroll, follow_logs, embedded_page) = view;
        let theme = super::TerminalModeOps(self.mode).theme();
        let pane_h = height.saturating_sub(1).max(4);
        let mut rows = Vec::new();
        PipelineStepsRenderer {
            theme,
            frame,
            steps: self.steps,
        }
        .push_rows(
            &mut rows,
            width.saturating_sub(2),
            pane_h.saturating_sub(2),
            Some(step_scroll),
        );
        let mut out = theme.pane_box_rows("Pipeline", "ZOOM", true, width, pane_h, &rows);
        out.push(LiveStatusBars { theme }.bottom_bar(
            width,
            command,
            branch,
            session_elapsed,
            completed,
            total,
            follow_logs,
            true,
            embedded_page,
        ));
        out
    }

    fn build_main(
        &self,
        dims: (usize, usize),
        summary: (&str, Option<&str>, Duration, usize, usize),
        active_banner: Option<(&str, Option<&str>, Duration)>,
        view: (usize, bool, bool, bool, bool),
    ) -> Vec<String> {
        let (width, height) = dims;
        let (command, branch, session_elapsed, completed, total) = summary;
        let (log_scroll, follow_logs, focused, zoomed, embedded_page) = view;
        let theme = super::TerminalModeOps(self.mode).theme();
        let bars = LiveStatusBars { theme };
        let status_line =
            theme.canvas_row(&bars.active_status_line(active_banner, self.steps), width);
        let pane_h = height.saturating_sub(2).max(4);
        let log_box = LogsPaneRenderer {
            mode: self.mode,
            logs: self.logs,
        }
        .build(width, pane_h, log_scroll, follow_logs, focused);
        let footer = bars.bottom_bar(
            width,
            command,
            branch,
            session_elapsed,
            completed,
            total,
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
    steps: &'a [LiveStepRow],
    logs: &'a [String],
}

impl ExpandedPageView<'_> {
    fn build(
        &self,
        dims: (usize, usize, usize),
        summary: (&str, Option<&str>, Duration, usize, usize),
        active_banner: Option<(&str, Option<&str>, Duration)>,
        view: (usize, bool, bool, usize),
    ) -> Vec<String> {
        let (width, height, frame) = dims;
        let (command, branch, session_elapsed, completed, total) = summary;
        let (log_scroll, follow_logs, focus_logs, step_scroll) = view;
        let theme = super::TerminalModeOps(self.mode).theme();
        let bars = LiveStatusBars { theme };
        let bar = super::BarRenderer(self.mode).gradient_bar(completed, total, 16, frame);
        let summary_text = match (completed * 100).checked_div(total) {
            Some(pct) => format!("{pct}% {completed}/{total}"),
            None => match active_banner {
                Some((_, Some(detail), _)) if detail.starts_with("Compiling ") => {
                    "Compiling...".to_owned()
                }
                Some((label, _, _)) => label.to_owned(),
                None => "Preparing...".to_owned(),
            },
        };
        let head = theme.canvas_row(
            &format!(
                " {} {}  {bar} {}",
                theme.bold(&format!("vmux {command}")),
                theme.muted(branch.unwrap_or("current")),
                theme.muted(&summary_text)
            ),
            width,
        );
        let status = theme.canvas_row(&bars.active_status_line(active_banner, self.steps), width);
        let rem = height.saturating_sub(3);
        let steps_renderer = PipelineStepsRenderer {
            theme,
            frame,
            steps: self.steps,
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
            let left = theme.pane_box_rows("Pipeline", "", !focus_logs, left_w, rem, &step_rows);
            let right = logs_renderer.build(right_w, rem, log_scroll, follow_logs, focus_logs);
            Theme::join_columns(&[left, right], "")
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
                theme.pane_box_rows("Pipeline", "", !focus_logs, width, step_h, &step_rows);
            stacked.extend(logs_renderer.build(width, log_h, log_scroll, follow_logs, focus_logs));
            stacked
        };
        let mut out = vec![head, status];
        out.extend(body);
        out.push(bars.bottom_bar(
            width,
            command,
            branch,
            session_elapsed,
            completed,
            total,
            follow_logs,
            false,
            true,
        ));
        out
    }
}
