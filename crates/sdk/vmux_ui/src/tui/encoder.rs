use std::fmt::Write as _;
use std::io::{self, Write};

use bevy_app::{App, AppExit, Plugin, PostUpdate};
use bevy_ecs::prelude::*;

use crate::tui::grid::CellGrid;
use crate::tui::render::TuiRenderSet;
use crate::tui::style::{CellModifiers, CellStyle, Color, ColorProfile};
use crate::tui::terminal::TerminalDriver;
use crate::tui::terminal_plugin::{TuiSession, TuiViewport};

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct EncodedAnsiFrame(pub Vec<u8>);

pub struct AnsiRenderPlugin;

impl Plugin for AnsiRenderPlugin {
    fn build(&self, app: &mut App) {
        if app
            .world_mut()
            .query::<&EncodedAnsiFrame>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("EncodedAnsiFrame"), EncodedAnsiFrame::default()));
        }
        app.add_systems(
            PostUpdate,
            (encode_frame, flush_terminal)
                .chain()
                .in_set(TuiRenderSet::Flush),
        );
    }
}

fn encode_frame(
    driver: Option<NonSend<TerminalDriver>>,
    sessions: Query<(&CellGrid, &TuiViewport), With<TuiSession>>,
    mut encoded: Query<&mut EncodedAnsiFrame>,
) {
    let Ok(mut encoded) = encoded.single_mut() else {
        return;
    };
    let Some((grid, viewport)) = sessions.iter().next() else {
        encoded.0.clear();
        return;
    };
    let profile = driver.as_ref().map_or(viewport.color_profile, |driver| {
        driver.options.color_profile
    });
    encoded.0 = Vec::<u8>::from(FrameDiffEncoder { profile, grid });
}

fn flush_terminal(
    driver: Option<NonSend<TerminalDriver>>,
    encoded: Query<&EncodedAnsiFrame>,
    mut grids: Query<&mut CellGrid, With<TuiSession>>,
    mut exits: MessageWriter<AppExit>,
) {
    if driver.is_none() {
        return;
    }
    let Ok(encoded) = encoded.single() else {
        return;
    };
    let Some(mut grid) = grids.iter_mut().next() else {
        return;
    };
    if !encoded.0.is_empty() {
        let mut stdout = io::stdout().lock();
        if stdout
            .write_all(&encoded.0)
            .and_then(|()| stdout.flush())
            .is_err()
        {
            exits.write(AppExit::error());
            return;
        }
    }
    let grid = &mut *grid;
    grid.front.clone_from(&grid.back);
    grid.committed_cursor = grid.cursor;
    grid.full_redraw = false;
}

#[derive(Clone, Copy)]
pub struct FrameDiffEncoder<'a> {
    pub profile: ColorProfile,
    pub grid: &'a CellGrid,
}

impl From<FrameDiffEncoder<'_>> for Vec<u8> {
    fn from(request: FrameDiffEncoder<'_>) -> Self {
        let profile = request.profile;
        let grid = request.grid;
        let mut changes = Vec::new();
        for row in 0..grid.rows {
            for col in 0..grid.cols {
                let idx = usize::from(row) * usize::from(grid.cols) + usize::from(col);
                let next = &grid.back[idx];
                if !next.continuation && (grid.full_redraw || grid.front[idx] != *next) {
                    changes.push((col, row, next));
                }
            }
        }
        let cursor = grid.cursor;
        let cursor_changed = grid.full_redraw || cursor != grid.committed_cursor;
        if changes.is_empty() && !cursor_changed {
            return Self::new();
        }
        let mut out = String::with_capacity(changes.len() * 12 + 64);
        out.push_str("\x1b[?2026h\x1b[?25l");
        let mut last_style: Option<CellStyle> = None;
        let mut last_pos: Option<(u16, u16)> = None;
        for (col, row, cell) in changes {
            if last_pos != Some((col, row)) {
                let _ = write!(out, "\x1b[{};{}H", row + 1, col + 1);
            }
            let style = CellStyle {
                fg: cell.style.fg.downgrade(profile),
                bg: cell.style.bg.downgrade(profile),
                modifiers: cell.style.modifiers,
            };
            if last_style != Some(style) {
                FrameDiffEncoder::write_sgr(&mut out, style);
                last_style = Some(style);
            }
            out.push_str(&cell.symbol);
            last_pos = Some((col.saturating_add(u16::from(cell.width.max(1))), row));
        }
        if last_style.is_some() {
            out.push_str("\x1b[0m");
        }
        if let Some((col, row)) = cursor {
            let _ = write!(out, "\x1b[{};{}H\x1b[?25h", row + 1, col + 1);
        }
        out.push_str("\x1b[?2026l");
        out.into_bytes()
    }
}

impl FrameDiffEncoder<'_> {
    fn write_sgr(out: &mut String, style: CellStyle) {
        out.push_str("\x1b[0");
        Self::write_modifiers(out, style.modifiers);
        Self::write_color(out, style.fg, false);
        Self::write_color(out, style.bg, true);
        out.push('m');
    }

    fn write_modifiers(out: &mut String, modifiers: CellModifiers) {
        if modifiers.bold {
            out.push_str(";1");
        }
        if modifiers.dim {
            out.push_str(";2");
        }
        if modifiers.italic {
            out.push_str(";3");
        }
        if modifiers.underline {
            out.push_str(";4");
        }
        if modifiers.reverse {
            out.push_str(";7");
        }
        if modifiers.strikethrough {
            out.push_str(";9");
        }
    }

    fn write_color(out: &mut String, color: Color, background: bool) {
        match color {
            Color::Reset => {}
            Color::Ansi(code) => {
                let base = match (background, code >= 8) {
                    (false, false) => 30 + code,
                    (false, true) => 90 + (code - 8),
                    (true, false) => 40 + code,
                    (true, true) => 100 + (code - 8),
                };
                let _ = write!(out, ";{base}");
            }
            Color::Indexed(index) => {
                let prefix = if background { 48 } else { 38 };
                let _ = write!(out, ";{prefix};5;{index}");
            }
            Color::Rgb(r, g, b) => {
                let prefix = if background { 48 } else { 38 };
                let _ = write!(out, ";{prefix};2;{r};{g};{b}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoder_hides_cursor_on_blur_without_cell_changes_and_skips_idle_focused_frames() {
        let mut grid = CellGrid::new(10, 4);
        grid.cursor = Some((3, 1));
        let first = Vec::<u8>::from(FrameDiffEncoder {
            profile: ColorProfile::TrueColor,
            grid: &grid,
        });
        let first_str = String::from_utf8(first).unwrap();
        assert!(first_str.contains("\x1b[2;4H\x1b[?25h"));
        grid.front.clone_from(&grid.back);
        grid.committed_cursor = grid.cursor;
        grid.full_redraw = false;

        let idle_focused = Vec::<u8>::from(FrameDiffEncoder {
            profile: ColorProfile::TrueColor,
            grid: &grid,
        });
        assert!(idle_focused.is_empty());

        grid.cursor = None;
        let blurred = Vec::<u8>::from(FrameDiffEncoder {
            profile: ColorProfile::TrueColor,
            grid: &grid,
        });
        let blurred_str = String::from_utf8(blurred).unwrap();
        assert!(blurred_str.contains("\x1b[?25l"));
        assert!(!blurred_str.contains("\x1b[?25h"));
        grid.front.clone_from(&grid.back);
        grid.committed_cursor = grid.cursor;
        grid.full_redraw = false;

        let idle_blurred = Vec::<u8>::from(FrameDiffEncoder {
            profile: ColorProfile::TrueColor,
            grid: &grid,
        });
        assert!(idle_blurred.is_empty());
    }
}
