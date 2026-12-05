use std::time::Duration;

use bevy_ecs::prelude::Component;
use vmux_tui::Theme;

use crate::tui_render::TerminalMode;
use crate::tui_render::builder_feed::BuildFeedSnapshot;
use crate::tui_render::builder_panes::{build_left_pane, build_right_pane};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BuilderTab {
    #[default]
    Overview,
    Diagnostics,
    Logs,
}

impl BuilderTab {
    pub(crate) fn next(self) -> Self {
        match self {
            Self::Overview => Self::Diagnostics,
            Self::Diagnostics => Self::Logs,
            Self::Logs => Self::Overview,
        }
    }

    pub(crate) fn prev(self) -> Self {
        match self {
            Self::Overview => Self::Logs,
            Self::Diagnostics => Self::Overview,
            Self::Logs => Self::Diagnostics,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BuilderStepState {
    Pending,
    Running,
    Done,
    Failed,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct BuilderView {
    pub(crate) tab: BuilderTab,
    pub(crate) selected_diag: usize,
    pub(crate) log_scroll: usize,
    pub(crate) follow_logs: bool,
    pub(crate) errors_only: bool,
    pub(crate) canceling: bool,
}

impl Default for BuilderView {
    fn default() -> Self {
        Self {
            tab: BuilderTab::Overview,
            selected_diag: 0,
            log_scroll: 0,
            follow_logs: true,
            errors_only: false,
            canceling: false,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_frame(
    mode: TerminalMode,
    cols: u16,
    rows: u16,
    frame: usize,
    view: &BuilderView,
    command: &str,
    branch: Option<&str>,
    profile: Option<&str>,
    commit: Option<&str>,
    elapsed: Duration,
    free_bytes: Option<u64>,
    lock_wait: Option<(&str, Duration)>,
    steps: &[(String, BuilderStepState, Option<Duration>)],
    feed: &BuildFeedSnapshot,
) -> String {
    let theme = mode.theme();
    let width = usize::from(cols).max(56);
    let height = usize::from(rows).max(16);
    let mut lines = Vec::with_capacity(height);

    lines.push(render_header(
        mode,
        width,
        frame,
        command,
        branch,
        profile,
        commit,
        elapsed,
        free_bytes,
        feed,
        view.canceling,
    ));

    let lock_rows = if let Some((target, wait_elapsed)) = lock_wait {
        lines.push(render_lock_banner(
            theme,
            width,
            frame,
            target,
            wait_elapsed,
            feed.lock_holder.as_deref(),
        ));
        1usize
    } else {
        0usize
    };

    lines.push(theme.muted(&"─".repeat(width)));

    let body_height = height.saturating_sub(4 + lock_rows).max(6);
    if width >= 90 {
        let left_width = (width * 35 / 100).clamp(30, 46);
        let right_width = width.saturating_sub(left_width + 1).max(32);
        let left = build_left_pane(mode, left_width, body_height, frame, steps, feed);
        let right = build_right_pane(mode, right_width, body_height, view, steps, feed);
        let divider = theme.muted("│");
        for idx in 0..body_height {
            let l = left.get(idx).map(String::as_str).unwrap_or("");
            let r = right.get(idx).map(String::as_str).unwrap_or("");
            lines.push(format!("{l}{divider}{r}"));
        }
    } else {
        let top_h = (body_height / 2).max(4);
        let bot_h = body_height.saturating_sub(top_h + 1).max(3);
        let left = build_left_pane(mode, width, top_h, frame, steps, feed);
        let right = build_right_pane(mode, width, bot_h, view, steps, feed);
        lines.extend(left);
        lines.push(theme.muted(&"─".repeat(width)));
        lines.extend(right);
    }

    lines.push(render_footer(theme, width, view));
    lines.truncate(height);
    lines.join("\n")
}

#[allow(clippy::too_many_arguments)]
fn render_header(
    mode: TerminalMode,
    width: usize,
    frame: usize,
    command: &str,
    branch: Option<&str>,
    profile: Option<&str>,
    commit: Option<&str>,
    elapsed: Duration,
    free_bytes: Option<u64>,
    feed: &BuildFeedSnapshot,
    canceling: bool,
) -> String {
    let theme = mode.theme();
    let spin = if canceling {
        theme.red("×")
    } else {
        theme.primary(TerminalMode::spinner(frame))
    };
    let mut left = format!(" {spin} {} {}", theme.bold("vmux"), theme.primary(command));
    if let Some(branch) = branch {
        left.push_str(&format!("  {}", theme.text(branch)));
    }
    if let Some(profile) = profile {
        left.push_str(&format!(" {}", theme.muted(&format!("· {profile}"))));
    }
    if let Some(commit) = commit {
        left.push_str(&format!(" {}", theme.muted(&format!("({commit})"))));
    }

    let mut right = String::new();
    if feed.error_count > 0 {
        right.push_str(&format!(
            "{} ",
            theme.red(&format!("{}E", feed.error_count))
        ));
    }
    if feed.warning_count > 0 {
        right.push_str(&format!(
            "{} ",
            theme.gold(&format!("{}W", feed.warning_count))
        ));
    }
    if feed.compiled_crates > 0 {
        right.push_str(&format!(
            "{} ",
            theme.green(&format!("{} crates", feed.compiled_crates))
        ));
    }
    if let Some(free) = free_bytes {
        right.push_str(&format!(
            "{} ",
            theme.muted(&format!("{:.0}GiB", TerminalMode::gib(free)))
        ));
    }
    right.push_str(&theme.muted(&TerminalMode::format_duration(elapsed)));
    right.push(' ');

    let right_w = Theme::display_width(&right);
    let max_left = width.saturating_sub(right_w + 1);
    let fitted_left = Theme::truncate_ellipsis(&left, max_left);
    let pad = width.saturating_sub(Theme::display_width(&fitted_left) + right_w);
    theme.surface_row(&format!("{fitted_left}{}{right}", " ".repeat(pad)), width)
}

fn render_lock_banner(
    theme: Theme,
    width: usize,
    frame: usize,
    target: &str,
    elapsed: Duration,
    holder: Option<&str>,
) -> String {
    let spin = TerminalMode::spinner(frame);
    let dur = TerminalMode::format_duration(elapsed);
    let holder_text = holder
        .map(|h| format!("held by {h}"))
        .unwrap_or_else(|| format!("target {target}"));
    let raw = format!(
        " {} {} {} ({dur})",
        theme.gold(spin),
        theme.gold("LOCK HELD"),
        theme.text(&holder_text)
    );
    let fitted = Theme::truncate_ellipsis(&raw, width);
    let pad = width.saturating_sub(Theme::display_width(&fitted));
    format!("{fitted}{}", " ".repeat(pad))
}

fn render_footer(theme: Theme, width: usize, view: &BuilderView) -> String {
    let follow = if view.follow_logs { "on" } else { "paused" };
    let filter = if view.errors_only { "errors" } else { "all" };
    let raw = format!(
        " {} Tabs  {} Move  {} Filter:{filter}  {} Follow:{follow}  {} Theme  {} Cancel",
        theme.bold("[1-3/Tab]"),
        theme.bold("[j/k]"),
        theme.bold("[e]"),
        theme.bold("[f]"),
        theme.bold("[t]"),
        theme.bold("[q]"),
    );
    let fitted = Theme::truncate_ellipsis(&raw, width);
    theme.surface_row(&fitted, width)
}
