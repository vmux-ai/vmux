use super::{AnsiBold, DisplayWidth, Palette, Theme, ThemePreset, TruncatedText};

#[derive(Clone, Copy, Debug)]
pub struct SurfaceRow<'a>(pub Theme, pub &'a str, pub usize);

impl From<SurfaceRow<'_>> for String {
    fn from(SurfaceRow(theme, text, width): SurfaceRow<'_>) -> Self {
        let color = theme.palette.surface;
        let trimmed = String::from(TruncatedText(text, width));
        let pad = width.saturating_sub(DisplayWidth::from(trimmed.as_str()).0);
        if theme.color {
            let bg = format!("\x1b[48;2;{};{};{}m", color.0, color.1, color.2);
            let body = trimmed.replace("\x1b[0m", &format!("\x1b[0m{bg}"));
            format!("{bg}{body}{}\x1b[0m", " ".repeat(pad))
        } else {
            format!("{trimmed}{}", " ".repeat(pad))
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct HeaderRow<'a>(pub Theme, pub &'a str, pub usize);

impl From<HeaderRow<'_>> for String {
    fn from(HeaderRow(theme, text, width): HeaderRow<'_>) -> Self {
        let color = theme.palette.header;
        let trimmed = String::from(TruncatedText(text, width));
        let pad = width.saturating_sub(DisplayWidth::from(trimmed.as_str()).0);
        if theme.color {
            let bg = format!("\x1b[48;2;{};{};{}m", color.0, color.1, color.2);
            let body = trimmed.replace("\x1b[0m", &format!("\x1b[0m{bg}"));
            format!("{bg}{body}{}\x1b[0m", " ".repeat(pad))
        } else {
            format!("{trimmed}{}", " ".repeat(pad))
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ThemeList(pub Theme, pub ThemePreset);

impl From<ThemeList> for String {
    fn from(ThemeList(theme, active): ThemeList) -> Self {
        let green = theme.palette.green;
        let mut out = String::new();
        for preset in ThemePreset::ALL {
            let marker = if preset == active {
                if theme.color {
                    format!("\x1b[38;2;{};{};{}m★\x1b[0m", green.0, green.1, green.2)
                } else {
                    "★".to_owned()
                }
            } else {
                " ".into()
            };
            let p = Palette::from(preset);
            let swatches = [p.primary, p.accent, p.green]
                .into_iter()
                .map(|rgb| {
                    if theme.color {
                        format!("\x1b[38;2;{};{};{}m●\x1b[0m", rgb.0, rgb.1, rgb.2)
                    } else {
                        "●".to_owned()
                    }
                })
                .collect::<Vec<_>>()
                .join("");
            let name = if preset == active {
                String::from(AnsiBold(theme, preset.as_ref()))
            } else {
                preset.as_ref().to_owned()
            };
            out.push_str(&format!("  {marker} {swatches}  {name}\n"));
        }
        out
    }
}
