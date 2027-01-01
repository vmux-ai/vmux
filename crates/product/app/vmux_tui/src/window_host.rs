use std::env;
use std::path::PathBuf;
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::PrimaryWindow;
use vmux_path::{DirectoryTreeCreated, DirectoryTreeRemoved};

use crate::grid::{AnsiApplied, TuiGrid};
use crate::render::RenderedFrame;
use crate::session::{TuiDisplay, TuiSessionPlugin};
use vmux_ui::tui::theme::BarPosition;

use crate::theme::{Palette, Theme, ThemePreset, ThemeStore};
use crate::world::{DesktopConfig, TuiRuntimePlugin};
use vmux_profile::Profile;

static NEXT_WINDOW_HOST_ID: AtomicU64 = AtomicU64::new(1);

struct StoreDirGuard(PathBuf);

impl From<PathBuf> for StoreDirGuard {
    fn from(path: PathBuf) -> Self {
        let _ = DirectoryTreeCreated::try_from(path.as_path());
        Self(path)
    }
}

impl Drop for StoreDirGuard {
    fn drop(&mut self) {
        let _ = DirectoryTreeRemoved::try_from(self.0.as_path());
    }
}

pub struct TuiWindowHost {
    pub(crate) app: App,
    _store_dir: StoreDirGuard,
    pub grid: TuiGrid,
    pub(crate) last_output: String,
    pub cols: u16,
    pub rows: u16,
}

impl From<(u16, u16, PathBuf, Option<ThemePreset>)> for TuiWindowHost {
    fn from((cols, rows, cwd, explicit_theme): (u16, u16, PathBuf, Option<ThemePreset>)) -> Self {
        let cols = cols.max(20);
        let rows = rows.max(6);
        let id = NEXT_WINDOW_HOST_ID.fetch_add(1, Ordering::Relaxed);
        let store_dir = env::temp_dir().join(format!("vmux-tui-win-{}-{id}", process::id()));
        let store_guard = StoreDirGuard::from(store_dir.clone());
        let saved_theme = Option::<ThemePreset>::from(ThemeStore::default());
        let is_explicit = explicit_theme.is_some() || saved_theme.is_some();
        let theme = explicit_theme.or(saved_theme).unwrap_or_default();
        let bar_position = BarPosition::from(ThemeStore::default());
        let sidebar_width = Option::<u16>::from(ThemeStore::default());
        let config = DesktopConfig::from((cwd.as_path(), Profile::current()));
        let mut app = App::new();
        app.add_plugins((
            TuiRuntimePlugin {
                cols,
                rows,
                store_root: store_dir.clone(),
                config,
                prefer_daemon: true,
            },
            TuiSessionPlugin {
                cols,
                rows,
                bar_position,
                sidebar_width,
                theme,
                explicit_theme: is_explicit,
                color: true,
            },
        ));
        app.finish();
        app.cleanup();
        let palette = Theme::from((theme, true)).palette;
        let mut host = Self {
            app,
            _store_dir: store_guard,
            grid: TuiGrid::from((cols, rows, palette.fg, palette.bg)),
            last_output: String::new(),
            cols,
            rows,
        };
        for _ in 0..4 {
            let _ = bool::from(TuiWindowHostMut(&mut host));
        }
        host
    }
}

pub struct TuiWindowHostMut<'a>(pub &'a mut TuiWindowHost);

impl From<TuiWindowHostMut<'_>> for bool {
    fn from(host: TuiWindowHostMut<'_>) -> Self {
        host.0.app.update();
        let world = host.0.app.world_mut();
        let mut frames =
            world.query_filtered::<(&RenderedFrame, &TuiDisplay), With<PrimaryWindow>>();
        let Ok((frame, display)) = frames.single(world) else {
            return false;
        };
        if frame.content.is_empty() || (!frame.full_clear && frame.content == host.0.last_output) {
            return false;
        }
        let palette = Theme::from((display.theme, true)).palette;
        let output = frame.content.clone();
        host.0.last_output = output.clone();
        if frame.full_clear {
            let _ = AnsiApplied::from((&mut host.0.grid, palette.fg, palette.bg));
        } else {
            host.0.grid.default_fg = palette.fg;
            host.0.grid.default_bg = palette.bg;
        }
        let _ = AnsiApplied::from((&mut host.0.grid, output.as_str(), palette));
        true
    }
}

impl From<TuiWindowHostMut<'_>> for Palette {
    fn from(host: TuiWindowHostMut<'_>) -> Self {
        let world = host.0.app.world_mut();
        let mut displays = world.query_filtered::<&TuiDisplay, With<PrimaryWindow>>();
        let theme = displays
            .single(world)
            .map(|display| display.theme)
            .unwrap_or_default();
        Theme::from((theme, true)).palette
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::thread;
    use std::time::{Duration, Instant};

    use crate::render::HitMap;
    use crate::theme::BarPosition;
    use crate::world::PaneRect;

    use super::*;

    #[test]
    fn step_renders_non_blank_frame_and_populates_hits_without_terminal_driver() {
        let dir = vmux_test::TempDir::new("vmux-tui-window").unwrap();
        let cols = 80;
        let rows = 24;
        let theme = ThemePreset::Nord;
        let store_dir = dir.path().join("store");
        fs::create_dir_all(&store_dir).unwrap();
        let mut app = App::new();
        app.add_plugins((
            TuiRuntimePlugin {
                cols,
                rows,
                store_root: store_dir.clone(),
                config: DesktopConfig::for_test(dir.path()),
                prefer_daemon: false,
            },
            TuiSessionPlugin {
                cols,
                rows,
                bar_position: BarPosition::Top,
                sidebar_width: None,
                theme,
                explicit_theme: true,
                color: true,
            },
        ));
        app.finish();
        app.cleanup();
        let palette = Theme::from((theme, true)).palette;
        let mut host = TuiWindowHost {
            app,
            _store_dir: StoreDirGuard(store_dir),
            grid: TuiGrid::from((cols, rows, palette.fg, palette.bg)),
            last_output: String::new(),
            cols,
            rows,
        };
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut stepped = false;
        let mut has_pane_rect = false;
        while Instant::now() < deadline {
            if bool::from(TuiWindowHostMut(&mut host)) {
                stepped = true;
            }
            let world = host.app.world_mut();
            has_pane_rect = world.query::<&PaneRect>().iter(world).next().is_some();
            if stepped && has_pane_rect {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(stepped);
        assert!(has_pane_rect);
        assert!(host.grid.cells.iter().any(|cell| cell.ch != ' '));
        let world = host.app.world_mut();
        let hit_map = world
            .query_filtered::<&HitMap, With<PrimaryWindow>>()
            .single(world)
            .unwrap();
        assert!(hit_map.sidebar_settings_row.is_some());
    }
}
