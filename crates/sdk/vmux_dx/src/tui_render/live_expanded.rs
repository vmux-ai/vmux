use std::time::Duration;

use super::TerminalMode;
use super::bars::ByteSize;
use super::live_panes::{LiveStatusBars, LogsPaneRenderer, PipelineStepsRenderer};
use super::progress::{LiveProgressSummary, LiveStepRow};
use crate::tui_theme::{SplitLayout, TextMeasure, Theme, ThemeFrame, ThemePaneBox, ThemeSurface};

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

impl From<&ExpandedLiveView<'_>> for String {
    fn from(view: &ExpandedLiveView<'_>) -> Self {
        let width = usize::from(view.cols).max(52);
        let height = usize::from(view.rows).max(14);
        let (log_scroll, follow_logs) = view.log_state;
        let (sidebar_open, zoomed, focus_logs, step_scroll, embedded_page) = view.layout_state;
        let theme = Theme::from(view.mode);
        let progress = LiveProgressSummary::from((
            theme,
            view.frame,
            true,
            view.completed,
            view.total,
            view.compiled_crates,
            view.active_banner,
            view.steps,
        ));
        let (side_w, _) = <(usize, usize)>::from(SplitLayout {
            total_width: width,
            sidebar_open: sidebar_open && !zoomed && !embedded_page,
            ratio_pct: 32,
            min_side: 28,
            max_side: 42,
        });
        let session = (view.command, view.branch, view.session_elapsed);
        let composed = if zoomed && !focus_logs {
            Vec::<Self>::from(ExpandedMainPane {
                mode: view.mode,
                progress: &progress,
                logs: view.logs,
                dims: (width, height, view.frame),
                session,
                view: (0, follow_logs, true, true, embedded_page),
                zoomed_pipeline: Some(step_scroll),
            })
        } else if side_w > 0 {
            let main_w = width.saturating_sub(side_w);
            let side = Vec::<Self>::from(ExpandedSidebar {
                mode: view.mode,
                progress: &progress,
                dims: (side_w, height, view.frame),
                meta_info: (
                    view.command,
                    view.branch,
                    view.profile,
                    view.free_bytes,
                    view.session_elapsed,
                ),
                focus_state: (!focus_logs, step_scroll),
            });
            let main = Vec::<Self>::from(ExpandedMainPane {
                mode: view.mode,
                progress: &progress,
                logs: view.logs,
                dims: (main_w, height, view.frame),
                session,
                view: (log_scroll, follow_logs, focus_logs, false, false),
                zoomed_pipeline: None,
            });
            let mut joined = Vec::with_capacity(side.len().max(main.len()));
            for row in 0..side.len().max(main.len()) {
                let left = side.get(row).map(Self::as_str).unwrap_or("");
                let right = main.get(row).map(Self::as_str).unwrap_or("");
                joined.push(format!("{left}{right}"));
            }
            joined
        } else if zoomed || (!embedded_page && !sidebar_open) {
            Vec::<Self>::from(ExpandedMainPane {
                mode: view.mode,
                progress: &progress,
                logs: view.logs,
                dims: (width, height, view.frame),
                session,
                view: (log_scroll, follow_logs, true, zoomed, embedded_page),
                zoomed_pipeline: None,
            })
        } else {
            Vec::<Self>::from(ExpandedPageView {
                mode: view.mode,
                progress: &progress,
                logs: view.logs,
                dims: (width, height, view.frame),
                session,
                view: (log_scroll, follow_logs, focus_logs, step_scroll),
            })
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
    progress: &'a LiveProgressSummary,
    dims: (usize, usize, usize),
    meta_info: (
        &'a str,
        Option<&'a str>,
        Option<&'a str>,
        Option<u64>,
        Duration,
    ),
    focus_state: (bool, usize),
}

impl From<ExpandedSidebar<'_>> for Vec<String> {
    fn from(sidebar: ExpandedSidebar<'_>) -> Self {
        let (width, height, frame) = sidebar.dims;
        let (command, branch, profile, free_bytes, session_elapsed) = sidebar.meta_info;
        let (focused, step_scroll) = sidebar.focus_state;
        let theme = Theme::from(sidebar.mode);
        let p = theme.palette;
        let inner = width.saturating_sub(1);
        let head_raw = format!(
            " {} {}",
            ThemeSurface::Primary(theme, "●"),
            ThemeSurface::Bold(theme, branch.unwrap_or("current"))
        );
        let trimmed = format!("{:.inner$}", TextMeasure(&head_raw));
        let pad = inner.saturating_sub(usize::from(TextMeasure(&trimmed)));
        let header_row = if theme.color {
            let bg = format!("\x1b[48;2;{};{};{}m", p.surface.0, p.surface.1, p.surface.2);
            format!(
                "{bg}{}{}\x1b[0m",
                trimmed.replace("\x1b[0m", &format!("\x1b[0m{bg}")),
                " ".repeat(pad)
            )
        } else {
            format!("{trimmed}{}", " ".repeat(pad))
        };
        let mut meta = format!("{command} · {}", profile.unwrap_or("dev"));
        if let Some(free) = free_bytes {
            meta.push_str(&format!(" · {:.0} GiB", f64::from(ByteSize(free))));
        }
        let bar_width = inner.saturating_sub(4).clamp(12, 24);
        let secs = session_elapsed.as_secs();
        let elapsed = if secs < 60 {
            format!("{secs}s")
        } else {
            format!("{}m {:02}s", secs / 60, secs % 60)
        };
        let stats = match sidebar
            .progress
            .progress_permille
            .map(|v| usize::from(v) / 10)
        {
            Some(pct) if sidebar.progress.compiled_crates > 0 => format!(
                " {pct:>3}% · {}/{} · {} crates · {elapsed}",
                sidebar.progress.completed,
                sidebar.progress.effective_total,
                sidebar.progress.compiled_crates
            ),
            Some(pct) => format!(
                " {pct:>3}% · {}/{} · {elapsed}",
                sidebar.progress.completed, sidebar.progress.effective_total
            ),
            None => format!(" {} · {elapsed}", sidebar.progress.fallback_status),
        };
        let head = if focused && theme.color {
            format!(
                "\x1b[1;38;2;{};{};{}mPIPELINE\x1b[0m",
                p.gold.0, p.gold.1, p.gold.2
            )
        } else if focused {
            "PIPELINE".to_owned()
        } else {
            ThemeSurface::Primary(theme, "PIPELINE").to_string()
        };
        let badge = if sidebar.progress.effective_total > 0 {
            let ratio = format!(
                " {}/{}",
                sidebar.progress.completed, sidebar.progress.effective_total
            );
            ThemeSurface::Muted(theme, &ratio).to_string()
        } else {
            String::new()
        };
        let mut rows = vec![
            header_row,
            format!("   {}", ThemeSurface::Muted(theme, &meta)),
            String::new(),
            format!(" {}", ThemeSurface::Muted(theme, "PROGRESS")),
            format!(" {:bar_width$}", sidebar.progress),
            ThemeSurface::Muted(theme, &stats).to_string(),
            String::new(),
            format!(" {head}{badge}"),
        ];
        let max_steps = height.saturating_sub(rows.len()).max(1);
        rows.extend(Self::from(PipelineStepsRenderer {
            theme,
            frame,
            steps: &sidebar.progress.effective_steps,
            inner,
            max_steps,
            manual_scroll: focused.then_some(step_scroll),
        }));
        Self::from(ThemeFrame {
            theme,
            rows: &rows,
            width,
            height,
            highlighted_edge: focused,
        })
    }
}

struct ExpandedMainPane<'a> {
    mode: TerminalMode,
    progress: &'a LiveProgressSummary,
    logs: &'a [String],
    dims: (usize, usize, usize),
    session: (&'a str, Option<&'a str>, Duration),
    view: (usize, bool, bool, bool, bool),
    zoomed_pipeline: Option<usize>,
}

impl From<ExpandedMainPane<'_>> for Vec<String> {
    fn from(pane: ExpandedMainPane<'_>) -> Self {
        let (width, height, frame) = pane.dims;
        let (command, branch, session_elapsed) = pane.session;
        let (log_scroll, follow_logs, focused, zoomed, embedded_page) = pane.view;
        let theme = Theme::from(pane.mode);
        if let Some(step_scroll) = pane.zoomed_pipeline {
            let pane_h = height.saturating_sub(1).max(4);
            let rows = Self::from(PipelineStepsRenderer {
                theme,
                frame,
                steps: &pane.progress.effective_steps,
                inner: width.saturating_sub(2),
                max_steps: pane_h.saturating_sub(2),
                manual_scroll: Some(step_scroll),
            });
            let mut out = Self::from(ThemePaneBox {
                theme,
                title: "Pipeline",
                badge: "ZOOM",
                focused: true,
                width,
                height: pane_h,
                rows: &rows,
            });
            out.push(String::from(LiveStatusBars {
                theme,
                width,
                command,
                branch,
                session_elapsed,
                progress: pane.progress,
                follow_logs,
                zoomed: true,
                embedded_page,
            }));
            return out;
        }
        let status_raw = format!(" {}", pane.progress.active_status);
        let trimmed = format!("{:.width$}", TextMeasure(&status_raw));
        let pad = width.saturating_sub(usize::from(TextMeasure(&trimmed)));
        let p = theme.palette;
        let status_line = if theme.color {
            let bg = format!("\x1b[48;2;{};{};{}m", p.bg.0, p.bg.1, p.bg.2);
            format!(
                "{bg}{}{}\x1b[0m",
                trimmed.replace("\x1b[0m", &format!("\x1b[0m{bg}")),
                " ".repeat(pad)
            )
        } else {
            format!("{trimmed}{}", " ".repeat(pad))
        };
        let pane_h = height.saturating_sub(2).max(4);
        let log_box = Self::from(LogsPaneRenderer {
            mode: pane.mode,
            logs: pane.logs,
            width,
            height: pane_h,
            log_scroll,
            follow_logs,
            focused,
        });
        let footer = String::from(LiveStatusBars {
            theme,
            width,
            command,
            branch,
            session_elapsed,
            progress: pane.progress,
            follow_logs,
            zoomed,
            embedded_page,
        });
        let mut out = Vec::with_capacity(height);
        out.push(status_line);
        out.extend(log_box);
        out.push(footer);
        out
    }
}

struct ExpandedPageView<'a> {
    mode: TerminalMode,
    progress: &'a LiveProgressSummary,
    logs: &'a [String],
    dims: (usize, usize, usize),
    session: (&'a str, Option<&'a str>, Duration),
    view: (usize, bool, bool, usize),
}

impl From<ExpandedPageView<'_>> for Vec<String> {
    fn from(page: ExpandedPageView<'_>) -> Self {
        let (width, height, frame) = page.dims;
        let (command, branch, session_elapsed) = page.session;
        let (log_scroll, follow_logs, focus_logs, step_scroll) = page.view;
        let theme = Theme::from(page.mode);
        let p = theme.palette;
        let canvas_row = |text: &str| {
            let trimmed = format!("{:.width$}", TextMeasure(text));
            let pad = width.saturating_sub(usize::from(TextMeasure(&trimmed)));
            if theme.color {
                let bg = format!("\x1b[48;2;{};{};{}m", p.bg.0, p.bg.1, p.bg.2);
                format!(
                    "{bg}{}{}\x1b[0m",
                    trimmed.replace("\x1b[0m", &format!("\x1b[0m{bg}")),
                    " ".repeat(pad)
                )
            } else {
                format!("{trimmed}{}", " ".repeat(pad))
            }
        };
        let summary_text = match page.progress.progress_permille.map(|v| usize::from(v) / 10) {
            Some(pct) if page.progress.compiled_crates > 0 => format!(
                "{pct}% {}/{} · {} crates",
                page.progress.completed,
                page.progress.effective_total,
                page.progress.compiled_crates
            ),
            Some(pct) => format!(
                "{pct}% {}/{}",
                page.progress.completed, page.progress.effective_total
            ),
            None => page.progress.fallback_status.to_owned(),
        };
        let head = canvas_row(&format!(
            " {} {}  {:16} {}",
            ThemeSurface::Bold(theme, &format!("vmux {command}")),
            ThemeSurface::Muted(theme, branch.unwrap_or("current")),
            page.progress,
            ThemeSurface::Muted(theme, &summary_text)
        ));
        let status = canvas_row(&format!(" {}", page.progress.active_status));
        let rem = height.saturating_sub(3);
        let wide = width >= 88;
        let (step_w, step_h, log_w, log_h) = if wide {
            let left_w = ((width * 36) / 100).clamp(30, 44);
            (left_w, rem, width.saturating_sub(left_w), rem)
        } else {
            let sh = (rem / 3).clamp(4, 9);
            (width, sh, width, rem.saturating_sub(sh).max(4))
        };
        let step_rows = Self::from(PipelineStepsRenderer {
            theme,
            frame,
            steps: &page.progress.effective_steps,
            inner: step_w.saturating_sub(2),
            max_steps: step_h.saturating_sub(2),
            manual_scroll: (!focus_logs).then_some(step_scroll),
        });
        let left = Self::from(ThemePaneBox {
            theme,
            title: "Pipeline",
            badge: "",
            focused: !focus_logs,
            width: step_w,
            height: step_h,
            rows: &step_rows,
        });
        let right = Self::from(LogsPaneRenderer {
            mode: page.mode,
            logs: page.logs,
            width: log_w,
            height: log_h,
            log_scroll,
            follow_logs,
            focused: focus_logs,
        });
        let mut out = vec![head, status];
        if wide {
            for row in 0..left.len().max(right.len()) {
                let l = left.get(row).map(String::as_str).unwrap_or("");
                let r = right.get(row).map(String::as_str).unwrap_or("");
                out.push(format!("{l}{r}"));
            }
        } else {
            out.extend(left);
            out.extend(right);
        }
        out.push(String::from(LiveStatusBars {
            theme,
            width,
            command,
            branch,
            session_elapsed,
            progress: page.progress,
            follow_logs,
            zoomed: false,
            embedded_page: true,
        }));
        out
    }
}
