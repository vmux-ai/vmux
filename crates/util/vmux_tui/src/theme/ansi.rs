use super::{Rgb, Theme};

impl Theme {
    pub fn fg(self, rgb: Rgb, text: &str) -> String {
        if self.color {
            format!("\x1b[38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
        } else {
            text.to_owned()
        }
    }

    pub fn fg_bold(self, rgb: Rgb, text: &str) -> String {
        if self.color {
            format!("\x1b[1;38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
        } else {
            text.to_owned()
        }
    }

    pub fn bold(self, text: &str) -> String {
        self.fg_bold(self.palette().fg, text)
    }

    pub fn text(self, text: &str) -> String {
        self.fg(self.palette().fg, text)
    }

    pub fn muted(self, text: &str) -> String {
        self.fg(self.palette().muted, text)
    }

    pub fn primary(self, text: &str) -> String {
        self.fg(self.palette().primary, text)
    }

    pub fn accent(self, text: &str) -> String {
        self.fg(self.palette().accent, text)
    }

    pub fn gold(self, text: &str) -> String {
        self.fg(self.palette().gold, text)
    }

    pub fn green(self, text: &str) -> String {
        self.fg(self.palette().green, text)
    }

    pub fn red(self, text: &str) -> String {
        self.fg(self.palette().red, text)
    }

    pub fn fg_bg_bold(self, fg: Rgb, bg: Rgb, text: &str) -> String {
        if self.color {
            format!(
                "\x1b[1;38;2;{};{};{};48;2;{};{};{}m{text}\x1b[0m",
                fg.0, fg.1, fg.2, bg.0, bg.1, bg.2
            )
        } else {
            text.to_owned()
        }
    }

    pub fn fg_bg(self, fg: Rgb, bg: Rgb, text: &str) -> String {
        if self.color {
            format!(
                "\x1b[38;2;{};{};{};48;2;{};{};{}m{text}\x1b[0m",
                fg.0, fg.1, fg.2, bg.0, bg.1, bg.2
            )
        } else {
            text.to_owned()
        }
    }
}
