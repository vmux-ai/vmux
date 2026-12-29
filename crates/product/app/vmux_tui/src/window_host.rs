use std::env;
use std::path::PathBuf;
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::PrimaryWindow;
use bevy_window::prelude::*;
use vmux_path::{DirectoryTreeCreated, DirectoryTreeRemoved};

use crate::grid::TuiGrid;
use crate::render::RenderedFrame;
use crate::session::{TuiDisplay, TuiInputQueue, TuiSessionPlugin};
use crate::theme::{Palette, Rgb, Theme, ThemePreset, ThemeStore};
use crate::world::{DesktopConfig, TuiRuntimePlugin};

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
    app: App,
    _store_dir: StoreDirGuard,
    grid: TuiGrid,
    last_output: String,
    cols: u16,
    rows: u16,
}

impl TuiWindowHost {
    pub fn new(cols: u16, rows: u16, cwd: PathBuf, explicit_theme: Option<ThemePreset>) -> Self {
        let cols = cols.max(20);
        let rows = rows.max(6);
        let id = NEXT_WINDOW_HOST_ID.fetch_add(1, Ordering::Relaxed);
        let store_dir = env::temp_dir().join(format!("vmux-tui-win-{}-{id}", process::id()));
        let store_guard = StoreDirGuard::from(store_dir.clone());
        let saved_theme = ThemeStore::load_explicit();
        let is_explicit = explicit_theme.is_some() || saved_theme.is_some();
        let theme = explicit_theme.or(saved_theme).unwrap_or_default();
        let bar_position = ThemeStore::load_bar_position();
        let sidebar_width = ThemeStore::load_sidebar_width();
        let config = DesktopConfig::load(&cwd);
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
        let palette = Theme::new(theme, true).palette();
        let mut host = Self {
            app,
            _store_dir: store_guard,
            grid: TuiGrid::new(cols, rows, palette.fg, palette.bg),
            last_output: String::new(),
            cols,
            rows,
        };
        for _ in 0..4 {
            let _ = TuiWindowHostMut(&mut host).step();
        }
        host
    }

    pub fn grid(&self) -> &TuiGrid {
        &self.grid
    }
}

pub struct TuiWindowHostMut<'a>(pub &'a mut TuiWindowHost);

impl TuiWindowHostMut<'_> {
    pub fn push_input(self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        let world = self.0.app.world_mut();
        let mut queues = world.query_filtered::<&mut TuiInputQueue, With<PrimaryWindow>>();
        if let Ok(mut queue) = queues.single_mut(world) {
            queue.chunks.push_back((bytes, true));
        }
    }

    pub fn resize(self, cols: u16, rows: u16) {
        let cols = cols.max(20);
        let rows = rows.max(6);
        if (cols, rows) == (self.0.cols, self.0.rows) {
            return;
        }
        self.0.cols = cols;
        self.0.rows = rows;
        let palette = TuiWindowHostMut(self.0).current_palette();
        self.0.grid.resize(cols, rows, palette.fg, palette.bg);
        self.0.last_output.clear();
        let world = self.0.app.world_mut();
        let mut windows =
            world.query_filtered::<(&mut Window, &mut TuiDisplay), With<PrimaryWindow>>();
        if let Ok((mut window, mut display)) = windows.single_mut(world) {
            display.cols = cols;
            display.rows = rows;
            display.full_clear = true;
            window
                .resolution
                .set_physical_resolution(u32::from(cols) * 8, u32::from(rows) * 16);
        }
    }

    pub fn step(self) -> bool {
        self.0.app.update();
        let world = self.0.app.world_mut();
        let mut frames =
            world.query_filtered::<(&RenderedFrame, &TuiDisplay), With<PrimaryWindow>>();
        let Ok((frame, display)) = frames.single(world) else {
            return false;
        };
        if frame.content.is_empty() || (!frame.full_clear && frame.content == self.0.last_output) {
            return false;
        }
        let palette = Theme::new(display.theme, true).palette();
        let output = frame.content.clone();
        self.0.last_output = output.clone();
        if frame.full_clear {
            self.0.grid.clear(palette.fg, palette.bg);
        } else {
            self.0.grid.default_fg = palette.fg;
            self.0.grid.default_bg = palette.bg;
        }
        self.0.grid.apply_ansi(&output, palette);
        true
    }

    pub fn should_exit(self) -> bool {
        let world = self.0.app.world_mut();
        let mut displays = world.query_filtered::<&TuiDisplay, With<PrimaryWindow>>();
        displays
            .single(world)
            .ok()
            .and_then(|display| display.exit.as_ref())
            .is_some()
    }

    pub fn background(self) -> Rgb {
        self.current_palette().bg
    }

    fn current_palette(self) -> Palette {
        let world = self.0.app.world_mut();
        let mut displays = world.query_filtered::<&TuiDisplay, With<PrimaryWindow>>();
        let theme = displays
            .single(world)
            .map(|display| display.theme)
            .unwrap_or_default();
        Theme::new(theme, true).palette()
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
        let palette = Theme::new(theme, true).palette();
        let mut host = TuiWindowHost {
            app,
            _store_dir: StoreDirGuard(store_dir),
            grid: TuiGrid::new(cols, rows, palette.fg, palette.bg),
            last_output: String::new(),
            cols,
            rows,
        };
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut stepped = false;
        let mut has_pane_rect = false;
        while Instant::now() < deadline {
            if TuiWindowHostMut(&mut host).step() {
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
        assert!(host.grid().cells.iter().any(|cell| cell.ch != ' '));
        let world = host.app.world_mut();
        let hit_map = world
            .query_filtered::<&HitMap, With<PrimaryWindow>>()
            .single(world)
            .unwrap();
        assert!(hit_map.sidebar_settings_row.is_some());
    }
}
