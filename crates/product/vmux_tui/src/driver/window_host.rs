use std::env;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::driver::io::TuiFs;
use crate::grid::TuiGrid;
use crate::render::RenderedFrame;
use crate::session::{TuiDisplay, TuiInputQueue, TuiSessionPlugin};
use crate::theme::{Rgb, Theme, ThemePreset, ThemeStore};
use crate::world::{DesktopConfig, TuiRuntimePlugin};

static NEXT_WINDOW_HOST_ID: AtomicU64 = AtomicU64::new(1);

pub struct TuiWindowHost {
    app: App,
    store_dir: PathBuf,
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
        let store_dir = env::temp_dir().join(format!("vmux-tui-win-{}-{id}", std::process::id()));
        TuiFs::ensure_dir(&store_dir);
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
            store_dir,
            grid: TuiGrid::new(cols, rows, palette.fg, palette.bg),
            last_output: String::new(),
            cols,
            rows,
        };
        for _ in 0..4 {
            let _ = host.step();
        }
        host
    }

    pub fn push_input(&mut self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        let world = self.app.world_mut();
        let mut queues = world.query_filtered::<&mut TuiInputQueue, With<PrimaryWindow>>();
        if let Ok(mut queue) = queues.single_mut(world) {
            queue.chunks.push_back((bytes, true));
        }
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        let cols = cols.max(20);
        let rows = rows.max(6);
        if (cols, rows) == (self.cols, self.rows) {
            return;
        }
        self.cols = cols;
        self.rows = rows;
        let palette = self.current_palette();
        self.grid.resize(cols, rows, palette.fg, palette.bg);
        self.last_output.clear();
        let world = self.app.world_mut();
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

    pub fn step(&mut self) -> bool {
        self.app.update();
        let world = self.app.world_mut();
        let mut frames =
            world.query_filtered::<(&RenderedFrame, &TuiDisplay), With<PrimaryWindow>>();
        let Ok((frame, display)) = frames.single(world) else {
            return false;
        };
        if frame.content.is_empty() || frame.content == self.last_output {
            return false;
        }
        let palette = Theme::new(display.theme, true).palette();
        let output = frame.content.clone();
        self.last_output = output.clone();
        self.grid.apply_ansi(&output, palette);
        true
    }

    pub fn grid(&self) -> &TuiGrid {
        &self.grid
    }

    pub fn should_exit(&mut self) -> bool {
        let world = self.app.world_mut();
        let mut displays = world.query_filtered::<&TuiDisplay, With<PrimaryWindow>>();
        displays
            .single(world)
            .ok()
            .and_then(|display| display.exit.as_ref())
            .is_some()
    }

    pub fn background(&mut self) -> Rgb {
        self.current_palette().bg
    }

    fn current_palette(&mut self) -> crate::theme::Palette {
        let world = self.app.world_mut();
        let mut displays = world.query_filtered::<&TuiDisplay, With<PrimaryWindow>>();
        let theme = displays
            .single(world)
            .map(|display| display.theme)
            .unwrap_or_default();
        Theme::new(theme, true).palette()
    }
}

impl Drop for TuiWindowHost {
    fn drop(&mut self) {
        TuiFs::remove_dir(&self.store_dir);
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use crate::render::HitMap;
    use crate::world::PaneRect;

    use super::*;

    #[test]
    fn step_renders_non_blank_frame_and_populates_hits_without_terminal_driver() {
        let dir = tempfile::tempdir().unwrap();
        let cols = 80;
        let rows = 24;
        let theme = ThemePreset::Nord;
        let store_dir = dir.path().join("store");
        TuiFs::ensure_dir(&store_dir);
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
                bar_position: crate::theme::BarPosition::Top,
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
            store_dir,
            grid: TuiGrid::new(cols, rows, palette.fg, palette.bg),
            last_output: String::new(),
            cols,
            rows,
        };
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut stepped = false;
        let mut has_pane_rect = false;
        while Instant::now() < deadline {
            if host.step() {
                stepped = true;
            }
            let world = host.app.world_mut();
            has_pane_rect = world.query::<&PaneRect>().iter(world).next().is_some();
            if stepped && has_pane_rect {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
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
