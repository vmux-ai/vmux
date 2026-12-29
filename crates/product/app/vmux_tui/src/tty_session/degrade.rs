use std::fmt::Write as _;
use std::iter::Peekable;
use std::str::Chars;

use crate::theme::Rgb;

use super::profile::{BoxDrawingMode, TerminalColorProfile, TtySessionProfile};

const ANSI16_PALETTE: [Rgb; 16] = [
    Rgb(0, 0, 0),
    Rgb(170, 0, 0),
    Rgb(0, 170, 0),
    Rgb(170, 85, 0),
    Rgb(0, 0, 170),
    Rgb(170, 0, 170),
    Rgb(0, 170, 170),
    Rgb(170, 170, 170),
    Rgb(85, 85, 85),
    Rgb(255, 85, 85),
    Rgb(85, 255, 85),
    Rgb(255, 255, 85),
    Rgb(85, 85, 255),
    Rgb(255, 85, 255),
    Rgb(85, 255, 255),
    Rgb(255, 255, 255),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ansi16Color(pub u8);

impl From<Rgb> for Ansi16Color {
    fn from(rgb: Rgb) -> Self {
        let mut best_idx = 0u8;
        let mut best_dist = u64::MAX;
        for (idx, candidate) in ANSI16_PALETTE.iter().enumerate() {
            let dr = i64::from(rgb.0) - i64::from(candidate.0);
            let dg = i64::from(rgb.1) - i64::from(candidate.1);
            let db = i64::from(rgb.2) - i64::from(candidate.2);
            let dist = (2 * dr * dr + 4 * dg * dg + 3 * db * db) as u64;
            if dist < best_dist {
                best_dist = dist;
                best_idx = idx as u8;
            }
        }
        Self(best_idx)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ansi256Color(pub u8);

impl From<Rgb> for Ansi256Color {
    fn from(rgb: Rgb) -> Self {
        let cube_level = |v: u8| -> u8 {
            if v < 48 {
                0
            } else if v < 115 {
                1
            } else {
                ((u16::from(v) - 35) / 40).min(5) as u8
            }
        };
        let cube_value = |level: u8| -> u8 { if level == 0 { 0 } else { 55 + level * 40 } };
        let (cr, cg, cb) = (cube_level(rgb.0), cube_level(rgb.1), cube_level(rgb.2));
        let cube_idx = 16 + 36 * cr + 6 * cg + cb;
        let cube_rgb = Rgb(cube_value(cr), cube_value(cg), cube_value(cb));
        let avg = ((u16::from(rgb.0) + u16::from(rgb.1) + u16::from(rgb.2)) / 3) as u8;
        let gray_step = if avg < 8 {
            0
        } else if avg > 238 {
            23
        } else {
            ((u16::from(avg) - 8 + 5) / 10).min(23) as u8
        };
        let gray_val = 8 + gray_step * 10;
        let gray_idx = 232 + gray_step;
        let dist = |a: Rgb, b: Rgb| -> u64 {
            let dr = i64::from(a.0) - i64::from(b.0);
            let dg = i64::from(a.1) - i64::from(b.1);
            let db = i64::from(a.2) - i64::from(b.2);
            (dr * dr + dg * dg + db * db) as u64
        };
        if dist(rgb, Rgb(gray_val, gray_val, gray_val)) < dist(rgb, cube_rgb) {
            Self(gray_idx)
        } else {
            Self(cube_idx)
        }
    }
}

#[derive(Clone, Copy)]
struct XtermIndexedRgb(u8);

impl From<XtermIndexedRgb> for Rgb {
    fn from(index: XtermIndexedRgb) -> Self {
        match index.0 {
            0..=15 => ANSI16_PALETTE[usize::from(index.0)],
            16..=231 => {
                let n = index.0 - 16;
                let map = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                Rgb(map(n / 36), map((n % 36) / 6), map(n % 6))
            }
            232..=255 => {
                let gray = 8 + (index.0 - 232) * 10;
                Rgb(gray, gray, gray)
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DegradedFrame(pub String);

impl From<(&str, &TtySessionProfile)> for DegradedFrame {
    fn from((frame, profile): (&str, &TtySessionProfile)) -> Self {
        if profile.color_profile == TerminalColorProfile::TrueColor
            && profile.box_drawing == BoxDrawingMode::Unicode
            && profile.supports_synchronized_output
            && profile.supports_kitty_keyboard
            && profile.supports_mouse_sgr
            && profile.supports_osc_hyperlinks
            && profile.supports_graphics_protocols
        {
            return Self(frame.to_owned());
        }
        let mut out = String::with_capacity(frame.len());
        let mut chars = frame.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\x1b' {
                let () = EscapeDispatch {
                    out: &mut out,
                    chars: &mut chars,
                    profile,
                }
                .into();
                continue;
            }
            let mapped = if profile.box_drawing == BoxDrawingMode::Ascii {
                match ch {
                    '╭' | '╮' | '╰' | '╯' | '┌' | '┐' | '└' | '┘' | '├' | '┤' | '┬' | '┴' | '┼'
                    | '╔' | '╗' | '╚' | '╝' | '╠' | '╣' | '╦' | '╩' | '╬' | '┏' | '┓' | '┗'
                    | '┛' => '+',
                    '─' | '━' | '═' => '-',
                    '│' | '┃' | '║' => '|',
                    '\u{e0b0}' => '>',
                    '●' | '⚙' => '*',
                    '·' | '…' => '.',
                    '⌕' => '/',
                    other => other,
                }
            } else {
                ch
            };
            out.push(mapped);
        }
        Self(out)
    }
}

struct EscapeDispatch<'a, 'b> {
    out: &'a mut String,
    chars: &'a mut Peekable<Chars<'b>>,
    profile: &'a TtySessionProfile,
}

impl From<EscapeDispatch<'_, '_>> for () {
    fn from(dispatch: EscapeDispatch<'_, '_>) -> Self {
        match dispatch.chars.peek().copied() {
            Some('[') => {
                dispatch.chars.next();
                let mut params = String::new();
                for next in dispatch.chars.by_ref() {
                    if ('\x40'..='\x7e').contains(&next) {
                        let () = CsiRewrite {
                            out: dispatch.out,
                            profile: dispatch.profile,
                            params: &params,
                            cmd: next,
                        }
                        .into();
                        return;
                    }
                    params.push(next);
                }
            }
            Some(']') => {
                let () = OscSequenceFilter {
                    out: dispatch.out,
                    chars: dispatch.chars,
                    osc_hyperlinks: dispatch.profile.supports_osc_hyperlinks,
                    graphics: dispatch.profile.supports_graphics_protocols,
                }
                .into();
            }
            Some('_') | Some('P') => {
                let () = StStringFilter {
                    out: dispatch.out,
                    chars: dispatch.chars,
                    graphics: dispatch.profile.supports_graphics_protocols,
                }
                .into();
            }
            Some(next) => {
                dispatch.chars.next();
                dispatch.out.push('\x1b');
                dispatch.out.push(next);
            }
            None => {}
        }
    }
}

struct CsiRewrite<'a> {
    out: &'a mut String,
    profile: &'a TtySessionProfile,
    params: &'a str,
    cmd: char,
}

impl From<CsiRewrite<'_>> for () {
    fn from(csi: CsiRewrite<'_>) -> Self {
        if let Some(priv_mode) = csi.params.strip_prefix('?') {
            let suppressed = match (priv_mode, csi.cmd) {
                ("2026", 'h' | 'l') => !csi.profile.supports_synchronized_output,
                ("1000" | "1002" | "1003" | "1006", 'h' | 'l') => !csi.profile.supports_mouse_sgr,
                _ => false,
            };
            if !suppressed {
                let _ = write!(csi.out, "\x1b[{}{}", csi.params, csi.cmd);
            }
            return;
        }
        if csi.cmd == 'u' && (csi.params.starts_with('>') || csi.params.starts_with('<')) {
            if csi.profile.supports_kitty_keyboard {
                let _ = write!(csi.out, "\x1b[{}{}", csi.params, csi.cmd);
            }
            return;
        }
        if csi.cmd == 'm' {
            let () = SgrRewrite {
                out: csi.out,
                profile: csi.profile.color_profile,
                params: csi.params,
            }
            .into();
            return;
        }
        let _ = write!(csi.out, "\x1b[{}{}", csi.params, csi.cmd);
    }
}

struct OscSequenceFilter<'a, 'b> {
    out: &'a mut String,
    chars: &'a mut Peekable<Chars<'b>>,
    osc_hyperlinks: bool,
    graphics: bool,
}

impl From<OscSequenceFilter<'_, '_>> for () {
    fn from(filter: OscSequenceFilter<'_, '_>) -> Self {
        filter.chars.next();
        let mut payload = String::new();
        let mut bel = false;
        while let Some(next) = filter.chars.next() {
            if next == '\x07' {
                bel = true;
                break;
            }
            if next == '\x1b' && filter.chars.peek() == Some(&'\\') {
                filter.chars.next();
                break;
            }
            payload.push(next);
        }
        let keep = if payload.starts_with("8;") {
            filter.osc_hyperlinks
        } else if payload.starts_with("1337;") {
            filter.graphics
        } else {
            filter.osc_hyperlinks || filter.graphics
        };
        if keep {
            let term = if bel { "\x07" } else { "\x1b\\" };
            let _ = write!(filter.out, "\x1b]{payload}{term}");
        }
    }
}

struct StStringFilter<'a, 'b> {
    out: &'a mut String,
    chars: &'a mut Peekable<Chars<'b>>,
    graphics: bool,
}

impl From<StStringFilter<'_, '_>> for () {
    fn from(filter: StStringFilter<'_, '_>) -> Self {
        let Some(intro) = filter.chars.next() else {
            return;
        };
        let mut payload = String::new();
        while let Some(next) = filter.chars.next() {
            if next == '\x1b' && filter.chars.peek() == Some(&'\\') {
                filter.chars.next();
                break;
            }
            payload.push(next);
        }
        if filter.graphics {
            let _ = write!(filter.out, "\x1b{intro}{payload}\x1b\\");
        }
    }
}

struct AnsiSgrCode(Option<String>);

impl From<(Rgb, bool, TerminalColorProfile)> for AnsiSgrCode {
    fn from((rgb, is_fg, profile): (Rgb, bool, TerminalColorProfile)) -> Self {
        match profile {
            TerminalColorProfile::Ansi256 => {
                let Ansi256Color(index) = Ansi256Color::from(rgb);
                Self(Some(format!("{};5;{index}", if is_fg { 38 } else { 48 })))
            }
            TerminalColorProfile::Ansi16 => {
                let Ansi16Color(index) = Ansi16Color::from(rgb);
                let sgr = match (is_fg, index) {
                    (true, 0..=7) => 30 + index,
                    (true, 8..=15) => 90 + (index - 8),
                    (false, 0..=7) => 40 + index,
                    (false, 8..=15) => 100 + (index - 8),
                    _ => 39,
                };
                Self(Some(sgr.to_string()))
            }
            TerminalColorProfile::Monochrome | TerminalColorProfile::TrueColor => Self(None),
        }
    }
}

#[derive(Clone, Copy)]
struct ExtendedSgrStep(usize);

impl From<(&[&str], bool, TerminalColorProfile, &mut Vec<String>)> for ExtendedSgrStep {
    fn from(
        (rest, is_fg, profile, emitted): (&[&str], bool, TerminalColorProfile, &mut Vec<String>),
    ) -> Self {
        let mode = rest.first().and_then(|v| v.parse::<u16>().ok());
        match mode {
            Some(2) if rest.len() >= 4 => {
                let rgb = Rgb(
                    rest[1].parse().unwrap_or(0),
                    rest[2].parse().unwrap_or(0),
                    rest[3].parse().unwrap_or(0),
                );
                if let Some(code) = AnsiSgrCode::from((rgb, is_fg, profile)).0 {
                    emitted.push(code);
                }
                Self(4)
            }
            Some(5) if rest.len() >= 2 => {
                let index = rest[1].parse::<u8>().unwrap_or(0);
                if profile == TerminalColorProfile::Ansi256 {
                    emitted.push(format!("{};5;{index}", if is_fg { 38 } else { 48 }));
                } else if profile == TerminalColorProfile::Ansi16 {
                    let rgb = Rgb::from(XtermIndexedRgb(index));
                    if let Some(code) = AnsiSgrCode::from((rgb, is_fg, profile)).0 {
                        emitted.push(code);
                    }
                }
                Self(2)
            }
            _ => Self(0),
        }
    }
}

struct SgrRewrite<'a> {
    out: &'a mut String,
    profile: TerminalColorProfile,
    params: &'a str,
}

impl From<SgrRewrite<'_>> for () {
    fn from(sgr: SgrRewrite<'_>) -> Self {
        if sgr.profile == TerminalColorProfile::TrueColor {
            let _ = write!(sgr.out, "\x1b[{}m", sgr.params);
            return;
        }
        if sgr.params.is_empty() {
            sgr.out.push_str("\x1b[0m");
            return;
        }
        let tokens: Vec<&str> = sgr.params.split(';').collect();
        let mut emitted: Vec<String> = Vec::new();
        let mut idx = 0usize;
        while idx < tokens.len() {
            let token = tokens[idx];
            if token.starts_with("4:") {
                let ul = if sgr.profile == TerminalColorProfile::Ansi256 {
                    token
                } else {
                    "4"
                };
                emitted.push(ul.to_owned());
                idx += 1;
                continue;
            }
            if token.starts_with("58:") {
                idx += 1;
                continue;
            }
            let code = token.parse::<u16>().unwrap_or(0);
            match code {
                38 | 48 => {
                    idx += 1 + ExtendedSgrStep::from((
                        &tokens[idx + 1..],
                        code == 38,
                        sgr.profile,
                        &mut emitted,
                    ))
                    .0;
                }
                58 => {
                    let step = match tokens.get(idx + 1).and_then(|v| v.parse::<u16>().ok()) {
                        Some(2) => 4,
                        Some(5) => 2,
                        _ => 0,
                    };
                    idx += 1 + step;
                }
                30..=37 | 40..=47 | 90..=97 | 100..=107 | 39 | 49 => {
                    if sgr.profile != TerminalColorProfile::Monochrome {
                        emitted.push(code.to_string());
                    }
                    idx += 1;
                }
                _ => {
                    emitted.push(token.to_owned());
                    idx += 1;
                }
            }
        }
        if !emitted.is_empty() {
            let _ = write!(sgr.out, "\x1b[{}m", emitted.join(";"));
        }
    }
}
