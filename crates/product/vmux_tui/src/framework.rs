use std::fmt::Write as _;

use bevy_app::{App, AppExit, Last, Plugin, PreUpdate, Startup};
use bevy_ecs::prelude::*;

use crate::driver::terminal::{TerminalDriver, TerminalDriverMut, TerminalIo};
use crate::input::{CsiInput, MouseEvent, RawKeyInput};
use crate::theme::{Theme, ThemePreset, ThemeStore};

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TuiFrameSet {
    Input,
    Render,
    Flush,
}

#[derive(Resource, Clone, Debug)]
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
        let (cols, rows) = if TerminalIo::is_tty() {
            TerminalIo::size()
        } else {
            (80, 24)
        };
        Self {
            title: "Vmux TUI".to_owned(),
            cols,
            rows,
            theme: ThemeStore::load(),
            color: TerminalIo::supports_color(),
            headless: !TerminalIo::is_tty(),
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
            .world()
            .get_resource::<TuiHostConfig>()
            .cloned()
            .unwrap_or_default();
        app.finish();
        app.cleanup();
        if config.headless || !TerminalIo::is_tty() {
            app.update();
            app.update();
            return app.should_exit().unwrap_or(AppExit::Success);
        }
        let Ok(driver) = TerminalDriver::enter(config.mouse_motion) else {
            return AppExit::error();
        };
        app.insert_resource(driver);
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
        app.insert_resource(self.config.clone())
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

pub struct TuiScreenMut<'a>(pub &'a mut TuiScreen);

impl TuiScreenMut<'_> {
    pub fn next_theme(&mut self) {
        self.0.theme = self.0.theme.next();
        self.0.full_clear = true;
    }

    pub fn prev_theme(&mut self) {
        self.0.theme = self.0.theme.prev();
        self.0.full_clear = true;
    }
}

#[derive(Component, Default, Clone, Debug)]
pub struct TuiFrame {
    pub content: String,
    pub dirty: bool,
    pub clear: bool,
}

pub struct TuiFrameOps<'a>(pub &'a TuiFrame);

pub struct TuiFrameMut<'a>(pub &'a mut TuiFrame);

impl TuiFrameMut<'_> {
    pub fn begin(&mut self) {
        self.0.content.clear();
        self.0.content.push_str("\x1b[?25l\x1b[0m");
        self.0.dirty = false;
    }

    pub fn finish(&mut self) {
        self.0.dirty = true;
    }

    pub fn put(&mut self, col: u16, row: u16, text: &str) {
        let _ = write!(self.0.content, "\x1b[{row};{col}H{text}");
    }
}

fn spawn_screen(config: Res<TuiHostConfig>, mut commands: Commands) {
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

#[allow(clippy::too_many_arguments)]
fn poll_input(
    mut driver: Option<ResMut<TerminalDriver>>,
    config: Res<TuiHostConfig>,
    mut screens: Query<&mut TuiScreen>,
    mut keys: MessageWriter<TuiKeyEvent>,
    mut mice: MessageWriter<TuiMouseEvent>,
    mut resizes: MessageWriter<TuiResizeEvent>,
    mut exits: MessageWriter<AppExit>,
) {
    let Some(driver) = driver.as_mut() else {
        return;
    };
    let Ok(mut screen) = screens.single_mut() else {
        return;
    };
    let (new_cols, new_rows) = TerminalIo::size();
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
    let Some((bytes, flush)) = TerminalDriverMut(driver).poll_chunk(timeout_ms) else {
        exits.write(AppExit::Success);
        return;
    };
    let mut idx = 0usize;
    while idx < bytes.len() {
        if !flush
            && (CsiInput(&bytes[idx..]).is_incomplete_escape()
                || RawKeyInput(&bytes[idx..]).is_incomplete_utf8())
        {
            TerminalDriverMut(driver).retain_tail(&bytes[idx..]);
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
    driver: Option<Res<TerminalDriver>>,
    mut screens: Query<(&mut TuiScreen, &mut TuiFrame)>,
) {
    let Some(_driver) = driver else {
        return;
    };
    for (mut screen, mut frame) in &mut screens {
        if frame.dirty {
            TerminalIo::write_frame(screen.full_clear || frame.clear, &frame.content);
            screen.full_clear = false;
            frame.clear = false;
            frame.dirty = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            (|mut query: Query<(&TuiScreen, &mut TuiFrame)>| {
                for (screen, mut frame) in &mut query {
                    TuiFrameMut(&mut frame).begin();
                    let (left, right) = TuiScreenOps(*screen).rect().split_vertical(30);
                    TuiFrameMut(&mut frame).draw_box(
                        left,
                        "Editor",
                        "1",
                        true,
                        &["fn main() {}".to_owned()],
                        TuiScreenOps(*screen).theme(),
                    );
                    TuiFrameMut(&mut frame).draw_box(
                        right,
                        "Logs",
                        "2",
                        false,
                        &["ready".to_owned()],
                        TuiScreenOps(*screen).theme(),
                    );
                    TuiFrameMut(&mut frame).finish();
                }
            })
            .in_set(TuiFrameSet::Render),
        );
        app.finish();
        app.cleanup();
        app.update();
        let mut frames = app.world_mut().query::<&TuiFrame>();
        let frame = frames.single(app.world()).unwrap();
        let plain = TuiFrameOps(frame).draw_plain_snapshot(60, 12);
        assert!(plain.contains("Editor"));
        assert!(plain.contains("Logs"));
        assert!(plain.contains("fn main() {}"));
        assert!(plain.contains("ready"));
    }
}
