use std::fmt;

use super::{Theme, ThemePreset};

#[derive(Clone, Copy)]
pub(crate) enum ThemeSurface<'a> {
    List(Theme, ThemePreset),
    Bold(Theme, &'a str),
    Muted(Theme, &'a str),
    Primary(Theme, &'a str),
    Accent(Theme, &'a str),
}

impl fmt::Display for ThemeSurface<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::List(theme, active) => {
                for preset in ThemePreset::ALL {
                    let marker = if preset == active {
                        if theme.color {
                            format!("{}★\x1b[0m", theme.palette.green)
                        } else {
                            "★".to_owned()
                        }
                    } else {
                        " ".into()
                    };
                    let swatches = Theme::from((preset, theme.color));
                    if preset == active {
                        writeln!(
                            f,
                            "  {marker} {swatches}  {}",
                            ThemeSurface::Bold(theme, preset.as_ref())
                        )?;
                    } else {
                        writeln!(f, "  {marker} {swatches}  {}", preset.as_ref())?;
                    }
                }
                Ok(())
            }
            Self::Bold(theme, text) => {
                if theme.color {
                    let rgb = theme.palette.fg;
                    write!(f, "\x1b[1;38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
                } else {
                    f.write_str(text)
                }
            }
            Self::Muted(theme, text) => {
                if theme.color {
                    let rgb = theme.palette.muted;
                    write!(f, "\x1b[38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
                } else {
                    f.write_str(text)
                }
            }
            Self::Primary(theme, text) => {
                if theme.color {
                    let rgb = theme.palette.primary;
                    write!(f, "\x1b[38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
                } else {
                    f.write_str(text)
                }
            }
            Self::Accent(theme, text) => {
                if theme.color {
                    let rgb = theme.palette.accent;
                    write!(f, "\x1b[38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
                } else {
                    f.write_str(text)
                }
            }
        }
    }
}
