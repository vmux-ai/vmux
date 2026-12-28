use bevy_app::{App, AppExit, Last, Plugin, PreUpdate, Startup};
use bevy_ecs::prelude::*;

use crate::input::{CsiInput, MouseEvent, RawKeyInput};
use crate::platform::{
    ColorSupported, InteractiveTty, TerminalChunkPolled, TerminalDimensions, TerminalFrameWritten,
};
use crate::terminal::TerminalDriver;
use crate::theme::{Theme, ThemePreset, ThemeStore};
use crate::tty_session::{DegradedFrame, TtySessionPlugin, TtySessionProfile, TtyTerminalModes};

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TuiFrameSet {
    Input,
    Render,
    Flush,
}

#[derive(Component, Clone, Debug)]
pub struct TuiHostConfig {
    pub title: String,
    pub cols: u16,
    pub rows: u16,
    pub theme: ThemePreset,
    pub color: bool,
    pub headless: bool,
    pub mouse_motion: bool,
    pub poll_ms: i32,
}

impl Default for TuiHostConfig {
    fn default() -> Self {
        let (cols, rows) = if InteractiveTty::from(()).0 {
            TerminalDimensions::from(()).0
        } else {
            (80, 24)
        };
        Self {
            title: "Vmux TUI".to_owned(),
            cols,
            rows,
            theme: ThemeStore::load(),
            color: ColorSupported::from(()).0,
            headless: !InteractiveTty::from(()).0,
            mouse_motion: false,
            poll_ms: 16,
        }
    }
}

impl TuiHostConfig {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Default::default()
        }
    }

    pub fn size(mut self, cols: u16, rows: u16) -> Self {
        self.cols = cols.max(20);
        self.rows = rows.max(6);
        self
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn color(mut self, enabled: bool) -> Self {
        self.color = enabled;
        self
    }

    pub fn headless(mut self) -> Self {
        self.headless = true;
        self
    }

    pub fn with_headless(mut self, headless: bool) -> Self {
        self.headless = headless;
        self
    }

    pub fn mouse_motion(mut self, enabled: bool) -> Self {
        self.mouse_motion = enabled;
        self
    }
}

#[derive(Clone, Debug, Default)]
pub struct TuiHostPlugin {
    config: TuiHostConfig,
}

impl TuiHostPlugin {
    pub fn new(config: TuiHostConfig) -> Self {
        Self { config }
    }

    pub fn titled(title: impl Into<String>) -> Self {
        Self {
            config: TuiHostConfig::new(title),
        }
    }

    pub fn headless(title: impl Into<String>) -> Self {
        Self {
            config: TuiHostConfig::new(title).headless(),
        }
    }

    pub fn size(mut self, cols: u16, rows: u16) -> Self {
        self.config = self.config.size(cols, rows);
        self
    }

    fn run_app(mut app: App) -> AppExit {
        let config = app
            .world_mut()
            .query::<&TuiHostConfig>()
            .iter(app.world())
            .next()
            .cloned()
            .unwrap_or_default();
        app.finish();
        app.cleanup();
        if config.headless || !InteractiveTty::from(()).0 {
            app.update();
            app.update();
            return app.should_exit().unwrap_or(AppExit::Success);
        }
        app.update();
        let profile = app
            .world_mut()
            .query::<&TtySessionProfile>()
            .iter(app.world())
            .next()
            .cloned()
            .unwrap_or_default();
        let modes = TtyTerminalModes::from((&profile, config.mouse_motion));
        let Ok(driver) = TerminalDriver::try_from(modes) else {
            return AppExit::error();
        };
        app.world_mut().spawn((Name::new("TerminalDriver"), driver));
        loop {
            app.update();
            if let Some(exit) = app.should_exit() {
                drop(app);
                return exit;
            }
        }
    }
}

impl Plugin for TuiHostPlugin {
    fn build(&self, app: &mut App) {
        let world = app.world_mut();
        if let Ok(mut existing) = world.query::<&mut TuiHostConfig>().single_mut(world) {
            *existing = self.config.clone();
        } else {
            world.spawn((Name::new("TuiHostConfig"), self.config.clone()));
        }
        app.add_plugins(TtySessionPlugin::default())
            .add_message::<TuiKeyEvent>()
            .add_message::<TuiMouseEvent>()
            .add_message::<TuiResizeEvent>()
            .configure_sets(Last, (TuiFrameSet::Render, TuiFrameSet::Flush).chain())
            .add_systems(Startup, spawn_screen)
            .add_systems(PreUpdate, poll_input.in_set(TuiFrameSet::Input))
            .add_systems(Last, flush_frame.in_set(TuiFrameSet::Flush))
            .set_runner(Self::run_app);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TuiRect {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

impl TuiRect {
    pub fn new(x: u16, y: u16, w: u16, h: u16) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(self, col: u16, row: u16) -> bool {
        col >= self.x
            && col < self.x.saturating_add(self.w)
            && row >= self.y
            && row < self.y.saturating_add(self.h)
    }

    pub fn inset(self, dx: u16, dy: u16) -> Self {
        Self {
            x: self.x.saturating_add(dx),
            y: self.y.saturating_add(dy),
            w: self.w.saturating_sub(dx.saturating_mul(2)),
            h: self.h.saturating_sub(dy.saturating_mul(2)),
        }
    }

    pub fn split_vertical(self, left_w: u16) -> (Self, Self) {
        let clamped = left_w.min(self.w);
        let left = Self::new(self.x, self.y, clamped, self.h);
        let right = Self::new(
            self.x.saturating_add(clamped),
            self.y,
            self.w.saturating_sub(clamped),
            self.h,
        );
        (left, right)
    }

    pub fn split_horizontal(self, top_h: u16) -> (Self, Self) {
        let clamped = top_h.min(self.h);
        let top = Self::new(self.x, self.y, self.w, clamped);
        let bottom = Self::new(
            self.x,
            self.y.saturating_add(clamped),
            self.w,
            self.h.saturating_sub(clamped),
        );
        (top, bottom)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TuiKeyCode {
    Char,
    Enter,
    Esc,
    Tab,
    Backspace,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Delete,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TuiKeyEvent {
    pub code: TuiKeyCode,
    pub ch: Option<char>,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

pub struct TuiKeyOps(pub TuiKeyEvent);

impl TuiKeyOps {
    pub fn key(code: TuiKeyCode) -> TuiKeyEvent {
        TuiKeyEvent {
            code,
            ch: None,
            ctrl: false,
            alt: false,
            shift: false,
        }
    }

    pub fn char(ch: char) -> TuiKeyEvent {
        TuiKeyEvent {
            code: TuiKeyCode::Char,
            ch: Some(ch),
            ctrl: false,
            alt: false,
            shift: ch.is_uppercase(),
        }
    }

    pub fn is_key(&self, code: TuiKeyCode) -> bool {
        self.0.code == code && !self.0.ctrl && !self.0.alt
    }

    pub fn is_char(&self, expected: char) -> bool {
        self.0.code == TuiKeyCode::Char
            && self.0.ch == Some(expected)
            && !self.0.ctrl
            && !self.0.alt
    }

    pub fn is_ctrl(&self, expected: char) -> bool {
        self.0.code == TuiKeyCode::Char
            && self.0.ch == Some(expected.to_ascii_lowercase())
            && self.0.ctrl
            && !self.0.alt
    }
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TuiMouseEvent {
    pub button: u16,
    pub col: u16,
    pub row: u16,
    pub pressed: bool,
}

pub struct TuiMouseOps(pub TuiMouseEvent);

impl TuiMouseOps {
    pub fn is_left_click(&self) -> bool {
        self.0.pressed && self.0.button == 0
    }

    pub fn is_scroll_up(&self) -> bool {
        self.0.button == 64
    }

    pub fn is_scroll_down(&self) -> bool {
        self.0.button == 65
    }
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TuiResizeEvent {
    pub cols: u16,
    pub rows: u16,
}

#[derive(Component, Clone, Copy, Debug)]
pub struct TuiScreen {
    pub cols: u16,
    pub rows: u16,
    pub theme: ThemePreset,
    pub color: bool,
    pub full_clear: bool,
}

pub struct TuiScreenOps(pub TuiScreen);

impl TuiScreenOps {
    pub fn theme(self) -> Theme {
        Theme::new(self.0.theme, self.0.color)
    }

    pub fn rect(self) -> TuiRect {
        TuiRect::new(1, 1, self.0.cols, self.0.rows)
    }
}

#[derive(Component, Default, Clone, Debug)]
pub struct TuiFrame {
    pub content: String,
    pub dirty: bool,
    pub clear: bool,
}

fn spawn_screen(config: Single<&TuiHostConfig>, mut commands: Commands) {
    commands.spawn((
        Name::new(config.title.clone()),
        TuiScreen {
            cols: config.cols,
            rows: config.rows,
            theme: config.theme,
            color: config.color,
            full_clear: true,
        },
        TuiFrame::default(),
    ));
}

fn poll_input(
    mut drivers: Query<&mut TerminalDriver>,
    config: Single<&TuiHostConfig>,
    mut screens: Query<&mut TuiScreen>,
    mut keys: MessageWriter<TuiKeyEvent>,
    mut mice: MessageWriter<TuiMouseEvent>,
    mut resizes: MessageWriter<TuiResizeEvent>,
    mut exits: MessageWriter<AppExit>,
) {
    let Ok(mut driver) = drivers.single_mut() else {
        return;
    };
    let Ok(mut screen) = screens.single_mut() else {
        return;
    };
    let (new_cols, new_rows) = TerminalDimensions::from(()).0;
    if (new_cols, new_rows) != (screen.cols, screen.rows) {
        screen.cols = new_cols;
        screen.rows = new_rows;
        screen.full_clear = true;
        resizes.write(TuiResizeEvent {
            cols: new_cols,
            rows: new_rows,
        });
    }
    let timeout_ms = if screen.full_clear { 0 } else { config.poll_ms };
    let Some((bytes, flush)) = TerminalChunkPolled::from((&mut driver.pending_input, timeout_ms)).0
    else {
        exits.write(AppExit::Success);
        return;
    };
    let mut idx = 0usize;
    while idx < bytes.len() {
        if !flush
            && (CsiInput(&bytes[idx..]).is_incomplete_escape()
                || RawKeyInput(&bytes[idx..]).is_incomplete_utf8())
        {
            driver.pending_input.extend_from_slice(&bytes[idx..]);
            break;
        }
        if let Some(mouse) = MouseEvent::parse(&bytes[idx..]) {
            mice.write(TuiMouseEvent {
                button: mouse.button,
                col: mouse.col,
                row: mouse.row,
                pressed: mouse.pressed,
            });
            idx += mouse.consumed;
            continue;
        }
        if let Some((event, consumed)) = RawKeyInput(&bytes[idx..]).parse() {
            keys.write(event);
            idx += consumed;
            continue;
        }
        if let Some(consumed) = CsiInput(&bytes[idx..]).csi_len() {
            idx += consumed;
            continue;
        }
        idx += 1;
    }
}

fn flush_frame(
    drivers: Query<&TerminalDriver>,
    profiles: Query<&TtySessionProfile>,
    mut screens: Query<(&mut TuiScreen, &mut TuiFrame)>,
) {
    if drivers.is_empty() {
        return;
    }
    let profile = profiles.iter().next();
    for (mut screen, mut frame) in &mut screens {
        if frame.dirty {
            if let Some(profile) = profile {
                let degraded = DegradedFrame::from((frame.content.as_str(), profile));
                let _ = TerminalFrameWritten::from((
                    screen.full_clear || frame.clear,
                    degraded.0.as_str(),
                ));
            } else {
                let _ = TerminalFrameWritten::from((
                    screen.full_clear || frame.clear,
                    frame.content.as_str(),
                ));
            }
            screen.full_clear = false;
            frame.clear = false;
            frame.dirty = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::*;
    use crate::frame::{TuiBoxDraw, TuiFrameSnapshot};

    #[test]
    fn framework_plugin_bootstraps_screen_and_renders_boxed_frame_headlessly() {
        let mut app = App::new();
        app.add_plugins(TuiHostPlugin::new(
            TuiHostConfig::new("Demo")
                .size(60, 12)
                .color(false)
                .headless(),
        ))
        .add_systems(
            Last,
            (|mut screens: Query<(&TuiScreen, &mut TuiFrame)>| {
                for (&screen, mut frame) in &mut screens {
                    frame.content.clear();
                    frame.content.push_str("\x1b[?25l\x1b[0m");
                    frame.dirty = false;
                    let (left, right) = TuiScreenOps(screen).rect().split_vertical(30);
                    let theme = TuiScreenOps(screen).theme();
                    let _ = write!(
                        frame.content,
                        "{}",
                        TuiBoxDraw {
                            rect: left,
                            title: "Editor",
                            badge: "1",
                            focused: true,
                            lines: &["fn main() {}".to_owned()],
                            theme,
                        }
                    );
                    let _ = write!(
                        frame.content,
                        "{}",
                        TuiBoxDraw {
                            rect: right,
                            title: "Logs",
                            badge: "2",
                            focused: false,
                            lines: &["ready".to_owned()],
                            theme,
                        }
                    );
                    frame.dirty = true;
                }
            })
            .in_set(TuiFrameSet::Render),
        );
        app.finish();
        app.cleanup();
        app.update();
        let mut frames = app.world_mut().query::<&TuiFrame>();
        let frame = frames.single(app.world()).unwrap();
        let plain = String::from(TuiFrameSnapshot {
            frame,
            cols: 60,
            rows: 12,
        });
        assert!(plain.contains("Editor"));
        assert!(plain.contains("Logs"));
        assert!(plain.contains("fn main() {}"));
        assert!(plain.contains("ready"));
    }
}
