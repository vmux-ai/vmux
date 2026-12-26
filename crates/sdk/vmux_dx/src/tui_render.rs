use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use crate::tui_theme::{Theme, ThemePreset};

pub(crate) use bars::{BarRenderer, ByteSize};
pub(crate) use cards::CardRenderer;
use input::CockpitInputPlugin;
use layout::CockpitLayoutPlugin;
pub(crate) use progress::ProgressRenderer;
pub(crate) use prompt::PromptRenderer;
pub(crate) use summary::SummaryRenderer;
pub(crate) use text::CompactPath;
#[cfg(test)]
pub(crate) use text::TextWrap;

mod bars;
mod cards;
mod input;
mod layout;
pub(crate) mod live_expanded;
mod live_panes;
mod panes;
pub(crate) mod progress;
mod prompt;
mod summary;
#[cfg(test)]
mod tests;
mod text;

pub(crate) struct CockpitPlugin;

impl Plugin for CockpitPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<TerminalKey>()
            .add_message::<CockpitDecided>()
            .add_message::<PromptDecided>()
            .configure_sets(Update, (CockpitSet::Input, CockpitSet::Render).chain())
            .add_plugins((CockpitInputPlugin, CockpitLayoutPlugin));
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum CockpitSet {
    Input,
    Render,
}

#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct TerminalMode {
    pub interactive: bool,
    pub color: bool,
    pub width: u16,
    pub theme: ThemePreset,
}

#[derive(Clone, Copy)]
pub(crate) struct TerminalModeOps(pub(crate) TerminalMode);

impl TerminalModeOps {
    pub(crate) fn theme(self) -> Theme {
        Theme::new(self.0.theme, self.0.color)
    }

    pub(crate) fn card_width(self) -> usize {
        usize::from(self.0.width).clamp(56, 86)
    }
}

pub(crate) struct ErrorHint<'a>(pub(crate) &'a str);

impl ErrorHint<'_> {
    pub(crate) fn suggest(self) -> Option<&'static str> {
        let message = self.0;
        if message.contains("Insufficient build space") {
            Some("Run `vmux cache clean --apply` or close unused builds to free disk space.")
        } else if message.contains("No completed") && message.contains("run vmux build") {
            Some("Remove `--no-build` to auto-build, or run the `vmux build` command shown above.")
        } else if message.contains("Branch has no worktree") {
            Some(
                "Run `git worktree list` to see active checkouts, or `vmux tui` to pick interactively.",
            )
        } else if message.contains("ambiguous") || message.contains("matches multiple worktrees") {
            Some("Pass the full branch name, or run `vmux tui` to select the exact worktree.")
        } else if message.contains("Not inside a Vmux repository") {
            Some("cd into a Vmux checkout or pass `--root /path/to/vmux`.")
        } else if message.contains("target cache lock") || message.contains("Target lock") {
            Some(
                "Another vmux build owns this target directory; wait for it or stop the other build.",
            )
        } else if message.contains("incomplete or has changed") {
            Some("Rebuild cleanly with `vmux build` before launching.")
        } else if message.contains("Build command exited with") {
            Some("Inspect the compiler diagnostic above, fix the issue, and re-run.")
        } else if message.contains("requires a terminal") {
            Some(
                "Run explicit subcommands like `vmux desktop`, `vmux build`, or `vmux cache status`.",
            )
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoticeStyle {
    Detail,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mascot {
    Idle,
    Cli,
    Storage,
    Lock,
    Seed,
    Tools,
    Cargo,
    Sign,
    Launch,
    Clean,
    Celebrate,
}

impl Mascot {
    pub(crate) fn from_step_name(name: &str) -> Self {
        let lower = name.to_ascii_lowercase();
        if lower.contains("cli") || lower.contains("bootstrap") {
            Self::Cli
        } else if lower.contains("clean") {
            Self::Clean
        } else if lower.contains("storage") || lower.contains("space") {
            Self::Storage
        } else if lower.contains("lock") {
            Self::Lock
        } else if lower.contains("seed") {
            Self::Seed
        } else if lower.contains("cargo")
            || lower.contains("compile")
            || lower.contains("lint")
            || lower.contains("build ")
        {
            Self::Cargo
        } else if lower.contains("sign")
            || lower.contains("bundle")
            || lower.contains("package")
            || lower.contains("publish")
        {
            Self::Sign
        } else if lower.contains("run") || lower.contains("launch") {
            Self::Launch
        } else if lower.contains("tool")
            || lower.contains("helper")
            || lower.contains("stylesheet")
            || lower.contains("dioxus")
            || lower.contains("wasm")
            || lower.contains("simulator")
            || lower.contains("doctor")
        {
            Self::Tools
        } else {
            Self::Idle
        }
    }

    pub(crate) fn face(self, tick: usize) -> &'static str {
        let frames: &[&str] = match self {
            Self::Idle => &["(•‿•)", "(•ᴗ•)"],
            Self::Cli => &["(•̀ᴗ•́)", "(•ᴗ•)✧"],
            Self::Storage => &["(•_•)", "(•‿•)"],
            Self::Lock => &["(·_·)", "(•_•)"],
            Self::Seed => &["(˘‿˘)", "(•‿•)"],
            Self::Tools => &["(•̀‿•́)", "(•ᴗ•)"],
            Self::Cargo => &["(•̀_•́)", "(•̀ᴗ•́)"],
            Self::Sign => &["(•ᴗ•)✧", "(•‿•)✦"],
            Self::Launch => &["(•ᴗ•)✦", "(^‿^)✧"],
            Self::Clean => &["(•‿•)✧", "(^‿^)"],
            Self::Celebrate => &["(•ᴗ•)✦"],
        };
        frames[tick % frames.len()]
    }

    pub(crate) fn quip(self) -> &'static str {
        match self {
            Self::Idle => "working...",
            Self::Cli => "updating dev cli...",
            Self::Storage => "checking storage...",
            Self::Lock => "waiting for target lock...",
            Self::Seed => "warming target cache...",
            Self::Tools => "preparing tools...",
            Self::Cargo => "compiling workspace...",
            Self::Sign => "signing & bundling...",
            Self::Launch => "launching app...",
            Self::Clean => "sweeping caches...",
            Self::Celebrate => "ready",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CockpitAction {
    Desktop,
    Build,
    CacheClean,
    CacheStatus,
    Doctor,
    Serve,
    ResetLayout,
    Quit,
}

impl CockpitAction {
    pub(crate) const ALL: [Self; 8] = [
        Self::Desktop,
        Self::Build,
        Self::CacheClean,
        Self::CacheStatus,
        Self::Doctor,
        Self::Serve,
        Self::ResetLayout,
        Self::Quit,
    ];

    pub(crate) fn glyph(self) -> &'static str {
        match self {
            Self::Desktop => "▸",
            Self::Build => "◆",
            Self::CacheClean => "◇",
            Self::CacheStatus => "◎",
            Self::Doctor => "✦",
            Self::Serve => "◉",
            Self::ResetLayout => "↺",
            Self::Quit => "×",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Desktop => "Launch Desktop",
            Self::Build => "Build App",
            Self::CacheClean => "Clean Cache",
            Self::CacheStatus => "Cache Status",
            Self::Doctor => "Toolchain Doctor",
            Self::Serve => "Serve Docs",
            Self::ResetLayout => "Reset Layout",
            Self::Quit => "Quit",
        }
    }

    pub(crate) fn subtitle(self) -> &'static str {
        match self {
            Self::Desktop => "Open desktop app (auto-builds if stale)",
            Self::Build => "Compile and bundle without launching",
            Self::CacheClean => "Preview and reclaim unused build caches",
            Self::CacheStatus => "Inspect free space and compile cache usage",
            Self::Doctor => "Verify CEF, signing identity, and tools",
            Self::Serve => "Run website and docs with live reload",
            Self::ResetLayout => "Reset inactive local layout files",
            Self::Quit => "Exit back to shell",
        }
    }

    pub(crate) fn command_id(self) -> Option<&'static str> {
        match self {
            Self::Desktop => Some("dx.desktop"),
            Self::Build => Some("dx.build"),
            Self::CacheClean => Some("dx.cache.clean"),
            Self::CacheStatus => Some("dx.cache.status"),
            Self::Doctor => Some("dx.doctor"),
            Self::Serve => Some("dx.serve"),
            Self::ResetLayout => Some("dx.reset-layout"),
            Self::Quit => None,
        }
    }

    pub(crate) fn uses_profile(self) -> bool {
        matches!(self, Self::Desktop | Self::Build | Self::ResetLayout)
    }

    pub(crate) fn mascot(self) -> Mascot {
        match self {
            Self::Desktop => Mascot::Launch,
            Self::Build => Mascot::Cargo,
            Self::CacheClean => Mascot::Clean,
            Self::CacheStatus => Mascot::Storage,
            Self::Doctor => Mascot::Tools,
            Self::Serve => Mascot::Idle,
            Self::ResetLayout => Mascot::Sign,
            Self::Quit => Mascot::Idle,
        }
    }

    pub(crate) fn preview_command(self, branch: Option<&str>, profile: CockpitProfile) -> String {
        let mut command = match self {
            Self::Desktop => "vmux desktop".to_owned(),
            Self::Build => "vmux build".to_owned(),
            Self::CacheClean => "vmux cache clean".to_owned(),
            Self::CacheStatus => "vmux cache status".to_owned(),
            Self::Doctor => "vmux doctor".to_owned(),
            Self::Serve => "vmux serve".to_owned(),
            Self::ResetLayout => "vmux reset-layout".to_owned(),
            Self::Quit => "exit".to_owned(),
        };
        if self == Self::Quit {
            return command;
        }
        if let Some(branch) = branch {
            if matches!(self, Self::CacheClean | Self::CacheStatus) {
                command.push_str(&format!(" -b {branch}"));
            } else {
                command.push_str(&format!(" {branch}"));
            }
        }
        if self.uses_profile() && profile != CockpitProfile::Dev {
            command.push_str(&format!(" -p {}", CockpitProfileOps(profile).as_str()));
        }
        command
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CockpitProfile {
    Dev,
    Local,
    Release,
}

pub(crate) struct CockpitProfileOps(pub(crate) CockpitProfile);

impl CockpitProfileOps {
    pub(crate) fn as_str(&self) -> &'static str {
        match self.0 {
            CockpitProfile::Dev => "dev",
            CockpitProfile::Local => "local",
            CockpitProfile::Release => "release",
        }
    }

    pub(crate) fn next(self) -> CockpitProfile {
        match self.0 {
            CockpitProfile::Dev => CockpitProfile::Local,
            CockpitProfile::Local => CockpitProfile::Release,
            CockpitProfile::Release => CockpitProfile::Dev,
        }
    }

    pub(crate) fn prev(self) -> CockpitProfile {
        match self.0 {
            CockpitProfile::Dev => CockpitProfile::Release,
            CockpitProfile::Local => CockpitProfile::Dev,
            CockpitProfile::Release => CockpitProfile::Local,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CockpitPanel {
    Spaces,
    Actions,
    Themes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CockpitInput {
    Up,
    Down,
    Left,
    Right,
    Tab,
    Leader,
    NextPane,
    ZoomPane,
    ToggleSidebar,
    FocusSpaces,
    FocusActions,
    FocusThemes,
    Profile,
    ThemeNext,
    ThemePrev,
    Enter,
    Escape,
    Quit,
    Interrupt,
    ToggleExpand,
    ToggleFollow,
    ConfirmYes,
    ConfirmNo,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TerminalKey(pub CockpitInput);

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub(crate) struct CockpitDecided {
    pub root: Entity,
    pub action: CockpitAction,
    pub branch: Option<String>,
    pub path: Option<PathBuf>,
    pub profile: CockpitProfile,
    pub theme: ThemePreset,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub(crate) struct PromptDecided {
    pub root: Entity,
    pub confirmed: bool,
    pub targets: Vec<PathBuf>,
}

#[derive(Component)]
pub(crate) struct Cockpit;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CockpitFocus(pub CockpitPanel);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CockpitSelection {
    pub action_index: usize,
    pub worktree_index: usize,
}

pub(crate) struct CockpitSelectionOps(pub(crate) CockpitSelection);

impl CockpitSelectionOps {
    pub(crate) fn action(self) -> CockpitAction {
        CockpitAction::ALL[self.0.action_index % CockpitAction::ALL.len()]
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CockpitLayout {
    pub zoomed: bool,
    pub sidebar_open: bool,
    pub leader_active: bool,
}

pub(super) struct ToggledSidebar {
    pub(super) layout: CockpitLayout,
    pub(super) focus: CockpitFocus,
}

impl From<(CockpitLayout, CockpitFocus)> for ToggledSidebar {
    fn from((mut layout, mut focus): (CockpitLayout, CockpitFocus)) -> Self {
        layout.sidebar_open = !layout.sidebar_open;
        if !layout.sidebar_open && focus.0 == CockpitPanel::Spaces {
            focus.0 = CockpitPanel::Actions;
        }
        Self { layout, focus }
    }
}

pub(super) struct CycledPane(pub(super) CockpitFocus);

impl From<(CockpitLayout, CockpitFocus, bool, isize)> for CycledPane {
    fn from(
        (layout, focus, has_worktrees, delta): (CockpitLayout, CockpitFocus, bool, isize),
    ) -> Self {
        let panes: &[CockpitPanel] = if !layout.sidebar_open || !has_worktrees {
            &[CockpitPanel::Actions, CockpitPanel::Themes]
        } else {
            &[
                CockpitPanel::Spaces,
                CockpitPanel::Actions,
                CockpitPanel::Themes,
            ]
        };
        let current = panes.iter().position(|p| *p == focus.0).unwrap_or(0) as isize;
        let next = (current + delta).rem_euclid(panes.len() as isize) as usize;
        Self(CockpitFocus(panes[next]))
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CockpitFrame(pub usize);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CockpitStatus(pub Option<String>);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CockpitStorage(pub Option<u64>);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CockpitViewport {
    pub cols: u16,
    pub rows: u16,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(crate) struct CockpitWorktree {
    pub branch: Option<String>,
    pub path: PathBuf,
    pub current: bool,
    pub dirty: bool,
}

pub(super) struct WorktreeFolder<'a>(pub(super) &'a str);

impl<'a> From<&'a CockpitWorktree> for WorktreeFolder<'a> {
    fn from(worktree: &'a CockpitWorktree) -> Self {
        Self(
            worktree
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("worktree"),
        )
    }
}

#[derive(Component, Clone, Debug)]
pub(crate) struct CleanPrompt {
    pub reclaimable_count: usize,
    pub free_bytes: u64,
    pub cache_bytes: u64,
    pub targets: Vec<PathBuf>,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PromptSelection(pub bool);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PromptFrame(pub usize);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RenderedFrame(pub String);
