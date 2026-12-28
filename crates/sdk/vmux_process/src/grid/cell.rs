use std::collections::VecDeque;
use std::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, Not};

use bevy_ecs::prelude::{Component, Entity};
use serde::{Deserialize, Serialize};
use vmux_ecs::time::Instant;
use vte::Parser;

use super::apc::ApcBuffer;
use super::media::{KittyTransferState, PendingImageDelete, PendingInlineImage};
use super::sixel::SixelDecoderState;

pub const DEFAULT_SCROLLBACK_LIMIT: usize = 10_000;
pub const DEFAULT_SYNC_TIMEOUT_MS: u64 = 500;
pub const MAX_SYNC_BUFFER_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TerminalColor {
    #[default]
    Default,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CellFlags(pub u16);

impl CellFlags {
    pub const EMPTY: Self = Self(0);
    pub const BOLD: Self = Self(1 << 0);
    pub const DIM: Self = Self(1 << 1);
    pub const ITALIC: Self = Self(1 << 2);
    pub const UNDERLINE: Self = Self(1 << 3);
    pub const DOUBLE_UNDERLINE: Self = Self(1 << 4);
    pub const UNDERCURL: Self = Self(1 << 5);
    pub const DOTTED_UNDERLINE: Self = Self(1 << 6);
    pub const DASHED_UNDERLINE: Self = Self(1 << 7);
    pub const INVERSE: Self = Self(1 << 8);
    pub const HIDDEN: Self = Self(1 << 9);
    pub const STRIKEOUT: Self = Self(1 << 10);
    pub const WIDE_CHAR: Self = Self(1 << 11);
    pub const WIDE_CHAR_SPACER: Self = Self(1 << 12);
    pub const LEADING_WIDE_CHAR_SPACER: Self = Self(1 << 13);
    pub const WRAPLINE: Self = Self(1 << 14);
    pub const ALL_UNDERLINES: Self = Self(
        Self::UNDERLINE.0
            | Self::DOUBLE_UNDERLINE.0
            | Self::UNDERCURL.0
            | Self::DOTTED_UNDERLINE.0
            | Self::DASHED_UNDERLINE.0,
    );
}

impl BitOr for CellFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for CellFlags {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for CellFlags {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self::Output {
        Self(self.0 & rhs.0)
    }
}

impl BitAndAssign for CellFlags {
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

impl Not for CellFlags {
    type Output = Self;

    fn not(self) -> Self::Output {
        Self(!self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalCell {
    pub ch: char,
    pub fg: TerminalColor,
    pub bg: TerminalColor,
    pub underline_color: Option<TerminalColor>,
    pub flags: CellFlags,
    pub width: u8,
    pub zerowidth: Option<Vec<char>>,
    pub hyperlink: Option<Box<str>>,
}

impl Default for TerminalCell {
    fn default() -> Self {
        Self {
            ch: ' ',
            fg: TerminalColor::Default,
            bg: TerminalColor::Default,
            underline_color: None,
            flags: CellFlags::EMPTY,
            width: 1,
            zerowidth: None,
            hyperlink: None,
        }
    }
}

impl From<TerminalColor> for TerminalCell {
    fn from(bg: TerminalColor) -> Self {
        Self {
            bg,
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TerminalCursor {
    pub row: usize,
    pub col: usize,
    pub fg: TerminalColor,
    pub bg: TerminalColor,
    pub underline_color: Option<TerminalColor>,
    pub flags: CellFlags,
    pub wrap_pending: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalRow {
    pub cells: Vec<TerminalCell>,
}

impl From<usize> for TerminalRow {
    fn from(cols: usize) -> Self {
        Self {
            cells: vec![TerminalCell::default(); cols],
        }
    }
}

impl From<(usize, TerminalColor)> for TerminalRow {
    fn from((cols, bg): (usize, TerminalColor)) -> Self {
        Self {
            cells: vec![TerminalCell::from(bg); cols],
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScreenBuffer {
    pub rows: Vec<TerminalRow>,
    pub cursor: TerminalCursor,
    pub saved_cursor: TerminalCursor,
    pub kitty_keyboard_stack: Vec<u8>,
}

impl From<(usize, usize)> for ScreenBuffer {
    fn from((cols, rows): (usize, usize)) -> Self {
        Self {
            rows: (0..rows).map(|_| TerminalRow::from(cols)).collect(),
            cursor: TerminalCursor::default(),
            saved_cursor: TerminalCursor::default(),
            kitty_keyboard_stack: Vec::new(),
        }
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalSize {
    pub cols: u16,
    pub rows: u16,
}

impl Default for TerminalSize {
    fn default() -> Self {
        Self { cols: 80, rows: 24 }
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalModes {
    pub autowrap: bool,
    pub origin: bool,
    pub insert: bool,
    pub linefeed_newline: bool,
    pub cursor_visible: bool,
    pub alt_screen: bool,
    pub bracketed_paste: bool,
    pub app_cursor_keys: bool,
    pub mouse_report_click: bool,
    pub mouse_drag: bool,
    pub mouse_motion: bool,
    pub sgr_mouse: bool,
    pub focus_in_out: bool,
    pub alternate_scroll: bool,
    pub sync_output_2026: bool,
    pub grapheme_clusters_2027: bool,
    pub kitty_keyboard_flags: u8,
}

impl Default for TerminalModes {
    fn default() -> Self {
        Self {
            autowrap: true,
            origin: false,
            insert: false,
            linefeed_newline: false,
            cursor_visible: true,
            alt_screen: false,
            bracketed_paste: false,
            app_cursor_keys: false,
            mouse_report_click: false,
            mouse_drag: false,
            mouse_motion: false,
            sgr_mouse: false,
            focus_in_out: false,
            alternate_scroll: true,
            sync_output_2026: false,
            grapheme_clusters_2027: false,
            kitty_keyboard_flags: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CommandBlockPhase {
    #[default]
    Prompt,
    Input,
    Output,
    Completed,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CommandBlock {
    pub prompt_row: usize,
    pub command_start_row: usize,
    pub command_start_col: usize,
    pub output_start_row: Option<usize>,
    pub output_end_row: Option<usize>,
    pub command_text: String,
    pub exit_code: Option<i32>,
    pub phase: CommandBlockPhase,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct HyperlinkSpan {
    pub row: usize,
    pub start_col: usize,
    pub end_col: usize,
    pub url: String,
    pub id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveHyperlink {
    pub url: String,
    pub id: Option<String>,
    pub row: usize,
    pub start_col: usize,
    pub end_col: usize,
    pub has_cells: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingHyperlink {
    pub row: usize,
    pub start_col: usize,
    pub end_col: usize,
    pub url: String,
    pub id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Osc133Signal {
    pub phase: CommandBlockPhase,
    pub row: usize,
    pub col: usize,
    pub exit_code: Option<i32>,
}

#[derive(Component, Default)]
pub struct TerminalParser {
    pub vte: Parser,
    pub(super) apc: ApcBuffer,
    pub(super) kitty: KittyTransferState,
    pub(super) sixel: SixelDecoderState,
}

#[derive(Component, Clone, Debug)]
pub struct TerminalGrid {
    pub cols: u16,
    pub rows: u16,
    pub primary: ScreenBuffer,
    pub alternate: ScreenBuffer,
    pub scrollback: VecDeque<TerminalRow>,
    pub max_scrollback: usize,
    pub scrollback_evicted: usize,
    pub display_offset: usize,
    pub scroll_top: usize,
    pub scroll_bottom: usize,
    pub tab_stops: Vec<bool>,
    pub dirty_lines: Vec<u64>,
    pub title: Option<String>,
    pub sync_pending_bytes: Vec<u8>,
    pub sync_started_at: Option<Instant>,
    pub sync_timeout_ms: u64,
    pub active_command_block: Option<Entity>,
    pub active_hyperlink: Option<ActiveHyperlink>,
    pub pending_osc133: Vec<Osc133Signal>,
    pub pending_hyperlinks: Vec<PendingHyperlink>,
    pub pending_replies: Vec<Vec<u8>>,
    pub pending_titles: Vec<String>,
    pub pending_bells: usize,
    pub pending_clipboard_writes: Vec<String>,
    pub image_sequence: u64,
    pub pending_images: Vec<PendingInlineImage>,
    pub pending_image_deletes: Vec<PendingImageDelete>,
}

impl Default for TerminalGrid {
    fn default() -> Self {
        Self::from(TerminalSize::default())
    }
}

impl From<TerminalSize> for TerminalGrid {
    fn from(size: TerminalSize) -> Self {
        Self::from((size.cols, size.rows, DEFAULT_SCROLLBACK_LIMIT))
    }
}

impl From<(u16, u16, usize)> for TerminalGrid {
    fn from((cols, rows, max_scrollback): (u16, u16, usize)) -> Self {
        let cols = cols.max(1);
        let rows = rows.max(1);
        let col_count = usize::from(cols);
        let row_count = usize::from(rows);
        let mut tab_stops = vec![false; col_count];
        let mut index = 0;
        while index < col_count {
            tab_stops[index] = true;
            index += 8;
        }
        let dirty_words = row_count.div_ceil(64);
        let mut dirty_lines = vec![0u64; dirty_words];
        for row in 0..row_count {
            dirty_lines[row / 64] |= 1u64 << (row % 64);
        }
        Self {
            cols,
            rows,
            primary: ScreenBuffer::from((col_count, row_count)),
            alternate: ScreenBuffer::from((col_count, row_count)),
            scrollback: VecDeque::new(),
            max_scrollback,
            scrollback_evicted: 0,
            display_offset: 0,
            scroll_top: 0,
            scroll_bottom: row_count,
            tab_stops,
            dirty_lines,
            title: None,
            sync_pending_bytes: Vec::new(),
            sync_started_at: None,
            sync_timeout_ms: DEFAULT_SYNC_TIMEOUT_MS,
            active_command_block: None,
            active_hyperlink: None,
            pending_osc133: Vec::new(),
            pending_hyperlinks: Vec::new(),
            pending_replies: Vec::new(),
            pending_titles: Vec::new(),
            pending_bells: 0,
            pending_clipboard_writes: Vec::new(),
            image_sequence: 0,
            pending_images: Vec::new(),
            pending_image_deletes: Vec::new(),
        }
    }
}
