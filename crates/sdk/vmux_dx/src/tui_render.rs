use std::fmt;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use crate::tui_theme::{Theme, ThemePreset};

pub(crate) use bars::BarRenderer;
pub(crate) use cards::CardRenderer;
use input::CockpitInputPlugin;
use layout::CockpitLayoutPlugin;
pub(crate) use progress::ProgressRenderer;
#[cfg(test)]
pub(crate) use prompt::PromptRenderer;
#[cfg(test)]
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

impl From<TerminalMode> for Theme {
    fn from(mode: TerminalMode) -> Self {
        Self::from((mode.theme, mode.color))
    }
}

pub(crate) struct ErrorHint<'a>(pub(crate) &'a str);

impl TryFrom<ErrorHint<'_>> for &'static str {
    type Error = ();

    fn try_from(hint: ErrorHint<'_>) -> Result<Self, Self::Error> {
        let message = hint.0;
        if message.contains("Insufficient build space") {
            Ok("Run `vmux cache clean --apply` or close unused builds to free disk space.")
        } else if message.contains("No completed") && message.contains("run vmux build") {
            Ok("Remove `--no-build` to auto-build, or run the `vmux build` command shown above.")
        } else if message.contains("Branch has no worktree") {
            Ok(
                "Run `git worktree list` to see active checkouts, or `vmux tui` to pick interactively.",
            )
        } else if message.contains("ambiguous") || message.contains("matches multiple worktrees") {
            Ok("Pass the full branch name, or run `vmux tui` to select the exact worktree.")
        } else if message.contains("Not inside a Vmux repository") {
            Ok("cd into a Vmux checkout or pass `--root /path/to/vmux`.")
        } else if message.contains("target cache lock") || message.contains("Target lock") {
            Ok(
                "Another vmux build owns this target directory; wait for it or stop the other build.",
            )
        } else if message.contains("incomplete or has changed") {
            Ok("Rebuild cleanly with `vmux build` before launching.")
        } else if message.contains("Build command exited with") {
            Ok("Inspect the compiler diagnostic above, fix the issue, and re-run.")
        } else if message.contains("requires a terminal") {
            Ok(
                "Run explicit subcommands like `vmux desktop`, `vmux build`, or `vmux cache status`.",
            )
        } else {
            Err(())
        }
    }
}

#[cfg(test)]
impl ErrorHint<'_> {
    pub(crate) fn suggest(self) -> Option<&'static str> {
        <&'static str>::try_from(self).ok()
    }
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

impl From<&str> for Mascot {
    fn from(name: &str) -> Self {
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
}

impl From<Mascot> for &'static [&'static str] {
    fn from(mascot: Mascot) -> Self {
        match mascot {
            Mascot::Idle => &["(•‿•)", "(•ᴗ•)"],
            Mascot::Cli => &["(•̀ᴗ•́)", "(•ᴗ•)✧"],
            Mascot::Storage => &["(•_•)", "(•‿•)"],
            Mascot::Lock => &["(·_·)", "(•_•)"],
            Mascot::Seed => &["(˘‿˘)", "(•‿•)"],
            Mascot::Tools => &["(•̀‿•́)", "(•ᴗ•)"],
            Mascot::Cargo => &["(•̀_•́)", "(•̀ᴗ•́)"],
            Mascot::Sign => &["(•ᴗ•)✧", "(•‿•)✦"],
            Mascot::Launch => &["(•ᴗ•)✦", "(^‿^)✧"],
            Mascot::Clean => &["(•‿•)✧", "(^‿^)"],
            Mascot::Celebrate => &["(•ᴗ•)✦"],
        }
    }
}

impl From<Mascot> for &'static str {
    fn from(mascot: Mascot) -> Self {
        match mascot {
            Mascot::Idle => "working...",
            Mascot::Cli => "updating dev cli...",
            Mascot::Storage => "checking storage...",
            Mascot::Lock => "waiting for target lock...",
            Mascot::Seed => "warming target cache...",
            Mascot::Tools => "preparing tools...",
            Mascot::Cargo => "compiling workspace...",
            Mascot::Sign => "signing & bundling...",
            Mascot::Launch => "launching app...",
            Mascot::Clean => "sweeping caches...",
            Mascot::Celebrate => "ready",
        }
    }
}

#[cfg(test)]
impl Mascot {
    pub(crate) fn from_step_name(name: &str) -> Self {
        Self::from(name)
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

impl AsRef<str> for CockpitAction {
    fn as_ref(&self) -> &str {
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
}

impl fmt::Display for CockpitAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Desktop => "vmux desktop",
            Self::Build => "vmux build",
            Self::CacheClean => "vmux cache clean",
            Self::CacheStatus => "vmux cache status",
            Self::Doctor => "vmux doctor",
            Self::Serve => "vmux serve",
            Self::ResetLayout => "vmux reset-layout",
            Self::Quit => "exit",
        })
    }
}

impl From<CockpitAction> for Mascot {
    fn from(action: CockpitAction) -> Self {
        match action {
            CockpitAction::Desktop => Self::Launch,
            CockpitAction::Build => Self::Cargo,
            CockpitAction::CacheClean => Self::Clean,
            CockpitAction::CacheStatus => Self::Storage,
            CockpitAction::Doctor => Self::Tools,
            CockpitAction::Serve => Self::Idle,
            CockpitAction::ResetLayout => Self::Sign,
            CockpitAction::Quit => Self::Idle,
        }
    }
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
}

impl From<CockpitAction> for Option<&'static str> {
    fn from(action: CockpitAction) -> Self {
        match action {
            CockpitAction::Desktop => Some("dx.desktop"),
            CockpitAction::Build => Some("dx.build"),
            CockpitAction::CacheClean => Some("dx.cache.clean"),
            CockpitAction::CacheStatus => Some("dx.cache.status"),
            CockpitAction::Doctor => Some("dx.doctor"),
            CockpitAction::Serve => Some("dx.serve"),
            CockpitAction::ResetLayout => Some("dx.reset-layout"),
            CockpitAction::Quit => None,
        }
    }
}

impl From<CockpitAction> for bool {
    fn from(action: CockpitAction) -> Self {
        matches!(
            action,
            CockpitAction::Desktop | CockpitAction::Build | CockpitAction::ResetLayout
        )
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CockpitProfile {
    Dev,
    Local,
    Release,
}

impl From<(CockpitProfile, isize)> for CockpitProfile {
    fn from((profile, delta): (CockpitProfile, isize)) -> Self {
        const ALL: [CockpitProfile; 3] = [
            CockpitProfile::Dev,
            CockpitProfile::Local,
            CockpitProfile::Release,
        ];
        let current = match profile {
            CockpitProfile::Dev => 0isize,
            CockpitProfile::Local => 1,
            CockpitProfile::Release => 2,
        };
        ALL[(current + delta).rem_euclid(ALL.len() as isize) as usize]
    }
}

impl AsRef<str> for CockpitProfile {
    fn as_ref(&self) -> &str {
        match self {
            Self::Dev => "dev",
            Self::Local => "local",
            Self::Release => "release",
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

impl From<CockpitSelection> for CockpitAction {
    fn from(selection: CockpitSelection) -> Self {
        CockpitAction::ALL[selection.action_index % CockpitAction::ALL.len()]
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CockpitLayout {
    pub zoomed: bool,
    pub sidebar_open: bool,
    pub leader_active: bool,
}

#[derive(Clone, Copy)]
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

#[derive(Clone, Copy)]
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
