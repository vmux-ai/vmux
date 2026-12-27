#![cfg(feature = "host")]

use alacritty_terminal::event::VoidListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags as AlacFlags;
use alacritty_terminal::term::{Config as AlacConfig, Term};
use alacritty_terminal::vte::ansi::{Color as AlacColor, NamedColor, Processor as AlacProcessor};
use bevy_app::App;
use bevy_ecs::prelude::Entity;
use vmux_terminal::grid::{
    CellFlags, TerminalBytesReceived, TerminalColor, TerminalGrid, TerminalGridPlugin,
    TerminalModes, TerminalParser, TerminalSize,
};

struct TermDims {
    cols: usize,
    rows: usize,
}

impl Dimensions for TermDims {
    fn total_lines(&self) -> usize {
        self.rows
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.cols
    }
}

struct OracleHarness {
    app: App,
    terminal: Entity,
    alac: Term<VoidListener>,
    alac_parser: AlacProcessor,
    cols: usize,
    rows: usize,
}

impl OracleHarness {
    fn new(cols: u16, rows: u16) -> Self {
        let mut app = App::new();
        app.add_plugins(TerminalGridPlugin);
        let size = TerminalSize { cols, rows };
        let terminal = app
            .world_mut()
            .spawn((
                TerminalGrid::from(size),
                TerminalParser::default(),
                TerminalModes::default(),
                size,
            ))
            .id();
        let dims = TermDims {
            cols: usize::from(cols),
            rows: usize::from(rows),
        };
        let alac = Term::new(AlacConfig::default(), &dims, VoidListener);
        Self {
            app,
            terminal,
            alac,
            alac_parser: AlacProcessor::new(),
            cols: usize::from(cols),
            rows: usize::from(rows),
        }
    }

    fn feed(&mut self, bytes: &[u8]) {
        self.alac_parser.advance(&mut self.alac, bytes);
        self.app.world_mut().write_message(TerminalBytesReceived {
            terminal: self.terminal,
            bytes: bytes.to_vec(),
        });
        self.app.update();
    }

    fn assert_equivalent(&self, label: &str) {
        let grid = self
            .app
            .world()
            .get::<TerminalGrid>(self.terminal)
            .expect("terminal grid present");
        let modes = self
            .app
            .world()
            .get::<TerminalModes>(self.terminal)
            .expect("terminal modes present");
        let screen = if modes.alt_screen {
            &grid.alternate
        } else {
            &grid.primary
        };
        let alac_cursor = self.alac.grid().cursor.point;
        assert_eq!(
            (screen.cursor.row, screen.cursor.col),
            (alac_cursor.line.0 as usize, alac_cursor.column.0),
            "[{label}] cursor mismatch"
        );
        for r in 0..self.rows {
            for c in 0..self.cols {
                let ours = &screen.rows[r].cells[c];
                let expected = &self.alac.grid()[Line(r as i32)][Column(c)];
                assert_eq!(
                    ours.ch, expected.c,
                    "[{label}] char mismatch at ({r},{c}): ours={ours:?} expected={expected:?}"
                );
                assert_eq!(
                    ours.fg,
                    map_alac_color(expected.fg, true),
                    "[{label}] fg mismatch at ({r},{c})"
                );
                assert_eq!(
                    ours.bg,
                    map_alac_color(expected.bg, false),
                    "[{label}] bg mismatch at ({r},{c})"
                );
                assert_eq!(
                    ours.underline_color,
                    expected
                        .underline_color()
                        .map(|color| map_alac_color(color, true)),
                    "[{label}] underline color mismatch at ({r},{c})"
                );
                assert_eq!(
                    ours.flags,
                    map_alac_flags(expected.flags),
                    "[{label}] flags mismatch at ({r},{c}): ours={:?} expected={:?}",
                    ours.flags,
                    expected.flags
                );
                let expected_zw: Option<Vec<char>> = expected
                    .zerowidth()
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_vec());
                assert_eq!(
                    ours.zerowidth, expected_zw,
                    "[{label}] zerowidth mismatch at ({r},{c})"
                );
            }
        }
    }
}

fn map_alac_color(color: AlacColor, is_fg: bool) -> TerminalColor {
    match color {
        AlacColor::Named(NamedColor::Foreground) if is_fg => TerminalColor::Default,
        AlacColor::Named(NamedColor::Background) if !is_fg => TerminalColor::Default,
        AlacColor::Named(NamedColor::Black) => TerminalColor::Indexed(0),
        AlacColor::Named(NamedColor::Red) => TerminalColor::Indexed(1),
        AlacColor::Named(NamedColor::Green) => TerminalColor::Indexed(2),
        AlacColor::Named(NamedColor::Yellow) => TerminalColor::Indexed(3),
        AlacColor::Named(NamedColor::Blue) => TerminalColor::Indexed(4),
        AlacColor::Named(NamedColor::Magenta) => TerminalColor::Indexed(5),
        AlacColor::Named(NamedColor::Cyan) => TerminalColor::Indexed(6),
        AlacColor::Named(NamedColor::White) => TerminalColor::Indexed(7),
        AlacColor::Named(NamedColor::BrightBlack) => TerminalColor::Indexed(8),
        AlacColor::Named(NamedColor::BrightRed) => TerminalColor::Indexed(9),
        AlacColor::Named(NamedColor::BrightGreen) => TerminalColor::Indexed(10),
        AlacColor::Named(NamedColor::BrightYellow) => TerminalColor::Indexed(11),
        AlacColor::Named(NamedColor::BrightBlue) => TerminalColor::Indexed(12),
        AlacColor::Named(NamedColor::BrightMagenta) => TerminalColor::Indexed(13),
        AlacColor::Named(NamedColor::BrightCyan) => TerminalColor::Indexed(14),
        AlacColor::Named(NamedColor::BrightWhite) => TerminalColor::Indexed(15),
        AlacColor::Indexed(idx) => TerminalColor::Indexed(idx),
        AlacColor::Spec(rgb) => TerminalColor::Rgb(rgb.r, rgb.g, rgb.b),
        AlacColor::Named(_) => TerminalColor::Default,
    }
}

fn map_alac_flags(flags: AlacFlags) -> CellFlags {
    let mut out = CellFlags::EMPTY;
    if flags.contains(AlacFlags::BOLD) {
        out |= CellFlags::BOLD;
    }
    if flags.contains(AlacFlags::DIM) {
        out |= CellFlags::DIM;
    }
    if flags.contains(AlacFlags::ITALIC) {
        out |= CellFlags::ITALIC;
    }
    if flags.contains(AlacFlags::UNDERLINE) {
        out |= CellFlags::UNDERLINE;
    }
    if flags.contains(AlacFlags::DOUBLE_UNDERLINE) {
        out |= CellFlags::DOUBLE_UNDERLINE;
    }
    if flags.contains(AlacFlags::UNDERCURL) {
        out |= CellFlags::UNDERCURL;
    }
    if flags.contains(AlacFlags::DOTTED_UNDERLINE) {
        out |= CellFlags::DOTTED_UNDERLINE;
    }
    if flags.contains(AlacFlags::DASHED_UNDERLINE) {
        out |= CellFlags::DASHED_UNDERLINE;
    }
    if flags.contains(AlacFlags::INVERSE) {
        out |= CellFlags::INVERSE;
    }
    if flags.contains(AlacFlags::HIDDEN) {
        out |= CellFlags::HIDDEN;
    }
    if flags.contains(AlacFlags::STRIKEOUT) {
        out |= CellFlags::STRIKEOUT;
    }
    if flags.contains(AlacFlags::WIDE_CHAR) {
        out |= CellFlags::WIDE_CHAR;
    }
    if flags.contains(AlacFlags::WIDE_CHAR_SPACER) {
        out |= CellFlags::WIDE_CHAR_SPACER;
    }
    if flags.contains(AlacFlags::LEADING_WIDE_CHAR_SPACER) {
        out |= CellFlags::LEADING_WIDE_CHAR_SPACER;
    }
    if flags.contains(AlacFlags::WRAPLINE) {
        out |= CellFlags::WRAPLINE;
    }
    out
}

struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn range(&mut self, upper: usize) -> usize {
        (self.next_u64() as usize) % upper
    }
}

fn generate_vt_op(rng: &mut SplitMix64, cols: usize, rows: usize) -> Vec<u8> {
    match rng.range(24) {
        0..=5 => {
            let len = 1 + rng.range(12);
            let mut buf = Vec::with_capacity(len);
            for _ in 0..len {
                buf.push(0x20 + (rng.range(95) as u8));
            }
            buf
        }
        6 => {
            let glyphs = ['漢', '字', '日', '本', '語', 'あ', 'い', '全', '角'];
            let mut s = String::new();
            for _ in 0..(1 + rng.range(4)) {
                s.push(glyphs[rng.range(glyphs.len())]);
            }
            s.into_bytes()
        }
        7 => match rng.range(6) {
            0 => b"\r\n".to_vec(),
            1 => b"\n".to_vec(),
            2 => b"\r".to_vec(),
            3 => b"\t".to_vec(),
            4 => b"\x08".to_vec(),
            _ => b"e\xcc\x81".to_vec(),
        },
        8 => {
            let r = 1 + rng.range(rows + 2);
            let c = 1 + rng.range(cols + 2);
            format!("\x1b[{r};{c}H").into_bytes()
        }
        9 => {
            let n = 1 + rng.range(5);
            let cmd = ['A', 'B', 'C', 'D', 'E', 'F', 'G', 'd'][rng.range(8)];
            format!("\x1b[{n}{cmd}").into_bytes()
        }
        10 => match rng.range(9) {
            0 => b"\x1b[0m".to_vec(),
            1 => b"\x1b[1;3;4;7m".to_vec(),
            2 => b"\x1b[2;9;22;23;24;27m".to_vec(),
            3 => format!("\x1b[3{};4{}m", rng.range(8), rng.range(8)).into_bytes(),
            4 => format!("\x1b[9{};10{}m", rng.range(8), rng.range(8)).into_bytes(),
            5 => format!("\x1b[38;5;{};48;5;{}m", rng.range(256), rng.range(256)).into_bytes(),
            6 => format!(
                "\x1b[38;2;{};{};{};48;2;{};{};{}m",
                rng.range(256),
                rng.range(256),
                rng.range(256),
                rng.range(256),
                rng.range(256),
                rng.range(256)
            )
            .into_bytes(),
            7 => format!("\x1b[4:{};58;5;{}m", 1 + rng.range(5), rng.range(256)).into_bytes(),
            _ => b"\x1b[39;49;59m".to_vec(),
        },
        11 => {
            let mode = rng.range(3);
            format!("\x1b[{mode}K").into_bytes()
        }
        12 => {
            let mode = if rng.range(2) == 0 { 0 } else { 2 };
            format!("\x1b[{mode}J").into_bytes()
        }
        13 => {
            let n = 1 + rng.range(4);
            let cmd = ['X', '@', 'P', 'L', 'M', 'S', 'T'][rng.range(7)];
            format!("\x1b[{n}{cmd}").into_bytes()
        }
        14 => {
            let top = 1 + rng.range(rows / 2);
            let bottom = top + 1 + rng.range(rows - top);
            format!("\x1b[{top};{bottom}r").into_bytes()
        }
        15 => b"\x1b[r".to_vec(),
        16 => match rng.range(5) {
            0 => b"\x1b7".to_vec(),
            1 => b"\x1b8".to_vec(),
            2 => b"\x1bM".to_vec(),
            3 => b"\x1bD".to_vec(),
            _ => b"\x1bE".to_vec(),
        },
        17 => {
            if rng.range(2) == 0 {
                b"\x1b[?1049h".to_vec()
            } else {
                b"\x1b[?1049l".to_vec()
            }
        }
        18 => {
            if rng.range(2) == 0 {
                b"\x1b[4h".to_vec()
            } else {
                b"\x1b[4l".to_vec()
            }
        }
        19 => {
            if rng.range(2) == 0 {
                b"\x1b[?7h".to_vec()
            } else {
                b"\x1b[?7l".to_vec()
            }
        }
        20 => {
            if rng.range(2) == 0 {
                b"\x1b[?6h".to_vec()
            } else {
                b"\x1b[?6l".to_vec()
            }
        }
        21 => match rng.range(3) {
            0 => b"\x1bH".to_vec(),
            1 => format!("\x1b[{}I", 1 + rng.range(3)).into_bytes(),
            _ => format!("\x1b[{}Z", 1 + rng.range(3)).into_bytes(),
        },
        22 => b"\x1b[3g".to_vec(),
        _ => b"\x1bc".to_vec(),
    }
}

#[test]
fn realistic_sgr_cjk_scroll_region_and_alt_screen_match_alacritty() {
    let mut harness = OracleHarness::new(24, 8);
    let stream = concat!(
        "\x1b[1;31;44mHello\x1b[0m \x1b[38;5;208m256\x1b[0m \x1b[38;2;12;34;56;48;2;90;80;70mRGB\x1b[0m\r\n",
        "\x1b[4:3;58:2::255:0:128mUndercurl\x1b[0m 日本語Wide\r\n",
        "Combining: e\u{0301} a\u{0308}\r\n",
        "\x1b[2;6r\x1b[6;1HLineInRegion1\nLineInRegion2\nLineInRegion3\n",
        "\x1b[2;1H\x1bMTopInsert\r\n",
        "\x1b[r\x1b[4;5H\x1b[3@INS\x1b[2P\x1b[2X",
        "\x1b[?1049h\x1b[2;3H\x1b[7mALT SCREEN\x1b[0m\x1b[?1049l",
        "\x1b[8;20H漢字WrapEdge!!"
    );
    harness.feed(stream.as_bytes());
    harness.assert_equivalent("realistic_full");
}

#[test]
fn wide_char_overwrite_and_margin_wrap_match_alacritty() {
    let mut harness = OracleHarness::new(10, 4);
    harness.feed("123456789漢".as_bytes());
    harness.assert_equivalent("wide_at_last_col");
    harness.feed("\x1b[2;2HX".as_bytes());
    harness.assert_equivalent("overwrite_wide_spacer");
    harness.feed("\x1b[2;1H語\x1b[2;1HY".as_bytes());
    harness.assert_equivalent("overwrite_wide_head");
}

#[test]
fn erase_above_and_line_clear_edge_cases_match_alacritty() {
    let mut harness = OracleHarness::new(12, 5);
    harness.feed(b"AAAAAAAAAAAA\r\nBBBBBBBBBBBB\r\nCCCCCCCCCCCC\r\nDDDDDDDDDDDD");
    harness.assert_equivalent("filled");
    harness.feed(b"\x1b[3;6H\x1b[1J");
    harness.assert_equivalent("ed_above_row_2");
    harness.feed(b"\x1b[4;12HZ\x1b[0K");
    harness.assert_equivalent("el_right_when_wrap_pending");
    harness.feed(b"\x1b[4;6H\x1b[1K");
    harness.assert_equivalent("el_left");
    harness.feed(b"\x1b[4;6H\x1b[2K");
    harness.assert_equivalent("el_all");
}

#[test]
fn seeded_differential_vt_streams_match_alacritty_cell_for_cell() {
    for seed in 1u64..=24 {
        let cols = 10 + ((seed as usize * 7) % 21);
        let rows = 5 + ((seed as usize * 3) % 9);
        let mut harness = OracleHarness::new(cols as u16, rows as u16);
        let mut rng = SplitMix64(seed.wrapping_mul(0xA5A5_5A5A_1234_5678));
        let mut combined = Vec::new();
        for step in 0..120 {
            let op = generate_vt_op(&mut rng, cols, rows);
            combined.extend_from_slice(&op);
            if step % 3 == 0 {
                let split = if combined.len() > 1 {
                    1 + rng.range(combined.len() - 1)
                } else {
                    combined.len()
                };
                let (first, rest) = combined.split_at(split);
                harness.feed(first);
                harness.feed(rest);
                combined.clear();
                harness.assert_equivalent(&format!("seed={seed} step={step}"));
            }
        }
        if !combined.is_empty() {
            harness.feed(&combined);
            harness.assert_equivalent(&format!("seed={seed} final"));
        }
    }
}
