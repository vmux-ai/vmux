use super::{Rgb, Theme};

#[derive(Clone, Copy, Debug)]
pub struct AnsiBold<'a>(pub Theme, pub &'a str);

impl From<AnsiBold<'_>> for String {
    fn from(AnsiBold(theme, text): AnsiBold<'_>) -> Self {
        if theme.color {
            let rgb = theme.palette.fg;
            format!("\x1b[1;38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
        } else {
            text.to_owned()
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct AnsiText<'a>(pub Theme, pub &'a str);

impl From<AnsiText<'_>> for String {
    fn from(AnsiText(theme, text): AnsiText<'_>) -> Self {
        if theme.color {
            let rgb = theme.palette.fg;
            format!("\x1b[38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
        } else {
            text.to_owned()
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct AnsiMuted<'a>(pub Theme, pub &'a str);

impl From<AnsiMuted<'_>> for String {
    fn from(AnsiMuted(theme, text): AnsiMuted<'_>) -> Self {
        if theme.color {
            let rgb = theme.palette.muted;
            format!("\x1b[38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
        } else {
            text.to_owned()
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct AnsiPrimary<'a>(pub Theme, pub &'a str);

impl From<AnsiPrimary<'_>> for String {
    fn from(AnsiPrimary(theme, text): AnsiPrimary<'_>) -> Self {
        if theme.color {
            let rgb = theme.palette.primary;
            format!("\x1b[38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
        } else {
            text.to_owned()
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct AnsiFgBgBold<'a>(pub Theme, pub Rgb, pub Rgb, pub &'a str);

impl From<AnsiFgBgBold<'_>> for String {
    fn from(AnsiFgBgBold(theme, fg, bg, text): AnsiFgBgBold<'_>) -> Self {
        if theme.color {
            format!(
                "\x1b[1;38;2;{};{};{};48;2;{};{};{}m{text}\x1b[0m",
                fg.0, fg.1, fg.2, bg.0, bg.1, bg.2
            )
        } else {
            text.to_owned()
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct AnsiFgBg<'a>(pub Theme, pub Rgb, pub Rgb, pub &'a str);

impl From<AnsiFgBg<'_>> for String {
    fn from(AnsiFgBg(theme, fg, bg, text): AnsiFgBg<'_>) -> Self {
        if theme.color {
            format!(
                "\x1b[38;2;{};{};{};48;2;{};{};{}m{text}\x1b[0m",
                fg.0, fg.1, fg.2, bg.0, bg.1, bg.2
            )
        } else {
            text.to_owned()
        }
    }
}
