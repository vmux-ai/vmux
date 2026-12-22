use std::env;
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use vmux_ecs::event::TerminalViewportState;
use vmux_ecs::profile::Profile;
use vmux_layout::settings::LayoutSettings;
use vmux_space::SpaceConfig;
#[cfg(test)]
use vmux_space::model::BOOTSTRAP_SPACE_ID;
use vmux_terminal::{TerminalSettings, TerminalTheme};

use crate::platform::{Host, TuiPlatform};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitAxis {
    Vertical,
    Horizontal,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

impl Rect {
    pub fn contains(self, col: u16, row: u16) -> bool {
        col >= self.x
            && col < self.x.saturating_add(self.w)
            && row >= self.y
            && row < self.y.saturating_add(self.h)
    }

    pub fn pty_size(self, pane_gap: bool) -> (u16, u16) {
        if pane_gap {
            (
                self.w.saturating_sub(2).max(2),
                self.h.saturating_sub(2).max(1),
            )
        } else {
            (self.w.max(2), self.h.max(1))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Divider {
    pub split: Entity,
    pub previous: Entity,
    pub next: Entity,
    pub axis: SplitAxis,
    pub x: u16,
    pub y: u16,
    pub len: u16,
    pub avail_span: u16,
    pub pair_span: u16,
    pub visible: bool,
}

impl Divider {
    pub fn hit(self, col: u16, row: u16) -> bool {
        match (self.axis, self.visible) {
            (SplitAxis::Vertical, true) => {
                col == self.x && row >= self.y && row < self.y.saturating_add(self.len)
            }
            (SplitAxis::Vertical, false) => {
                (col == self.x || col.saturating_add(1) == self.x)
                    && row >= self.y
                    && row < self.y.saturating_add(self.len)
            }
            (SplitAxis::Horizontal, true) => {
                row == self.y && col >= self.x && col < self.x.saturating_add(self.len)
            }
            (SplitAxis::Horizontal, false) => {
                (row == self.y || row.saturating_add(1) == self.y)
                    && col >= self.x
                    && col < self.x.saturating_add(self.len)
            }
        }
    }

    pub fn touches_junction(self, col: u16, row: u16) -> bool {
        if !self.visible {
            return false;
        }
        match self.axis {
            SplitAxis::Vertical => {
                col == self.x
                    && (row.saturating_add(1) == self.y || row == self.y.saturating_add(self.len))
            }
            SplitAxis::Horizontal => {
                row == self.y
                    && (col.saturating_add(1) == self.x || col == self.x.saturating_add(self.len))
            }
        }
    }
}

#[derive(Clone)]
pub struct PaneView {
    pub pane: Entity,
    pub terminal: Option<Entity>,
    pub title: String,
    pub url: String,
    pub rect: Rect,
    pub focused: bool,
    pub viewport: Option<TerminalViewportState>,
    pub scroll_top: Option<u32>,
}

#[derive(Clone)]
pub struct DesktopConfig {
    pub profile: Profile,
    pub layout: Option<LayoutSettings>,
    pub terminal: Option<TerminalSettings>,
    pub spaces: Option<SpaceConfig>,
    pub startup_url: Option<String>,
    pub shell_override: Option<String>,
    pub cwd: PathBuf,
    pub isolated_config: bool,
}

impl DesktopConfig {
    pub fn load(cwd: &Path) -> Self {
        Self::load_for_profile(cwd, Profile::current())
    }

    pub fn load_for_profile(cwd: &Path, profile: Profile) -> Self {
        Self {
            profile,
            layout: None,
            terminal: None,
            spaces: None,
            startup_url: None,
            shell_override: None,
            cwd: cwd.to_path_buf(),
            isolated_config: false,
        }
    }

    #[cfg(test)]
    pub fn for_test(cwd: &Path) -> Self {
        let terminal = TerminalSettings {
            shell: Some("/bin/sh".into()),
            confirm_close: false,
            themes: vec![TerminalTheme::resolve_from(
                &TerminalSettings::default(),
                "default",
            )],
            ..Default::default()
        };
        let mut spaces = SpaceConfig::default();
        let cwd_text = cwd.to_string_lossy();
        if !cwd_text.is_empty() {
            vmux_space::SpaceProjectRecord {
                space_id: BOOTSTRAP_SPACE_ID.to_string(),
                project: vmux_space::SpaceProject::at(cwd_text.into_owned()),
            }
            .remember_into(&mut spaces);
        }
        Self {
            profile: Profile::named("tui-test"),
            layout: Some(LayoutSettings::default()),
            terminal: Some(terminal),
            spaces: Some(spaces),
            startup_url: Some("vmux://terminal/".into()),
            shell_override: Some("/bin/sh".into()),
            cwd: cwd.to_path_buf(),
            isolated_config: true,
        }
    }

    pub(crate) fn resolve_shell_override(terminal: &TerminalSettings) -> Option<String> {
        if let Ok(override_shell) = env::var("VMUX_SHELL")
            && !override_shell.trim().is_empty()
        {
            return Some(override_shell);
        }
        let default_env_shell = TerminalTheme::default_shell();
        let has_explicit_shell = terminal
            .shell
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty())
            || terminal.themes.iter().any(|entry| {
                entry.name == terminal.default_theme
                    && !entry.shell.trim().is_empty()
                    && entry.shell != default_env_shell
            });
        if has_explicit_shell {
            None
        } else {
            Host::login_shell()
        }
    }
}

#[derive(Resource, Clone)]
pub(crate) struct BootConfig {
    pub layout: Option<LayoutSettings>,
    pub terminal: Option<TerminalSettings>,
    pub spaces: Option<SpaceConfig>,
    pub startup_url: Option<String>,
    pub shell_override: Option<String>,
    pub cwd: PathBuf,
    pub isolated_config: bool,
    pub cols: u16,
    pub rows: u16,
    pub store_root: PathBuf,
    pub profile: Profile,
}

#[derive(Resource, Default)]
pub(crate) struct CommandTracker {
    pub dispatched: bool,
    pub space_picker_requested: bool,
    pub choose_tree_requested: bool,
    pub find_window_requested: bool,
    pub find_window_query: Option<String>,
    pub rename_tab_requested: Option<(Entity, String)>,
    pub settings_requested: bool,
    pub exit_requested: bool,
    pub prev_pages: usize,
    pub(super) close_requested: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TreeEntryKind {
    Space {
        space: Entity,
        tab_count: usize,
        collapsed: bool,
    },
    Tab {
        space: Entity,
        tab: Entity,
        pane_count: usize,
        collapsed: bool,
    },
    Pane {
        space: Entity,
        tab: Entity,
        pane: Entity,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TreeEntry {
    pub kind: TreeEntryKind,
    pub label: String,
    pub detail: String,
    pub active: bool,
    pub preview: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FindWindowEntry {
    pub space: Entity,
    pub tab: Entity,
    pub pane: Entity,
    pub space_name: String,
    pub tab_name: String,
    pub title: String,
    pub detail: String,
    pub active: bool,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TerminalScrollTop(pub u32);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TerminalPtySize(pub u16, pub u16);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PaneRect {
    pub rect: Rect,
    pub terminal: Option<Entity>,
    pub focused: bool,
}

#[derive(Component)]
pub(super) struct SurfaceReadySent;
