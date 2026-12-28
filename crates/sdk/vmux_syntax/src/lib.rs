use std::sync::OnceLock;

pub use dark::GITHUB_DARK;
pub use highlight::HighlightSpan;
#[cfg(feature = "syntaxes")]
pub use highlight::HighlightedLines;
pub use light::GITHUB_LIGHT;
#[cfg(feature = "syntaxes")]
pub use syntaxes::{GrammarPack, ResolvedGrammar};
use syntect::highlighting::{
    Color, FontStyle, ScopeSelectors, StyleModifier, Theme, ThemeItem, ThemeSettings,
};

mod dark;
mod highlight;
mod light;
#[cfg(feature = "syntaxes")]
mod syntaxes;

#[derive(Clone, Copy)]
struct Token {
    scope: &'static str,
    colour: PaletteColour,
    style: FontStyle,
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub background: PaletteColour,
    pub foreground: PaletteColour,
    pub selection: PaletteColour,
    pub line_highlight: PaletteColour,
    pub caret: PaletteColour,
    pub ansi: [PaletteColour; 16],
    tokens: &'static [Token],
}

impl From<bool> for Palette {
    fn from(dark: bool) -> Self {
        if dark { GITHUB_DARK } else { GITHUB_LIGHT }
    }
}

impl From<&Palette> for Theme {
    fn from(palette: &Palette) -> Self {
        let settings = ThemeSettings {
            background: Some(Color::from(palette.background)),
            foreground: Some(Color::from(palette.foreground)),
            selection: Some(Color::from(palette.selection)),
            line_highlight: Some(Color::from(palette.line_highlight)),
            caret: Some(Color::from(palette.caret)),
            ..Default::default()
        };

        let mut scopes = Vec::with_capacity(palette.tokens.len());
        for token in palette.tokens {
            if let Ok(item) = ThemeItem::try_from(*token) {
                scopes.push(item);
            }
        }

        Self {
            name: None,
            author: None,
            settings,
            scopes,
        }
    }
}

impl From<Palette> for Theme {
    fn from(palette: Palette) -> Self {
        Self::from(&palette)
    }
}

#[derive(Clone, Copy)]
pub struct CachedTheme(pub &'static Theme);

impl From<bool> for CachedTheme {
    fn from(dark: bool) -> Self {
        static DARK: OnceLock<Theme> = OnceLock::new();
        static LIGHT: OnceLock<Theme> = OnceLock::new();
        let theme = if dark {
            DARK.get_or_init(|| Theme::from(&GITHUB_DARK))
        } else {
            LIGHT.get_or_init(|| Theme::from(&GITHUB_LIGHT))
        };
        Self(theme)
    }
}

impl TryFrom<Token> for ThemeItem {
    type Error = ();

    fn try_from(token: Token) -> Result<Self, Self::Error> {
        let scope = token.scope.parse::<ScopeSelectors>().map_err(|_| ())?;
        Ok(Self {
            scope,
            style: StyleModifier {
                foreground: Some(Color::from(token.colour)),
                background: None,
                font_style: Some(token.style),
            },
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaletteColour(pub [u8; 3]);

impl From<u32> for PaletteColour {
    fn from(value: u32) -> Self {
        Self([
            ((value >> 16) & 0xff) as u8,
            ((value >> 8) & 0xff) as u8,
            (value & 0xff) as u8,
        ])
    }
}

impl From<PaletteColour> for [u8; 3] {
    fn from(colour: PaletteColour) -> Self {
        colour.0
    }
}

impl From<PaletteColour> for Color {
    fn from(colour: PaletteColour) -> Self {
        Self {
            r: colour.0[0],
            g: colour.0[1],
            b: colour.0[2],
            a: 0xff,
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "syntaxes")]
    use std::path::Path;

    use syntect::highlighting::Highlighter;
    use syntect::parsing::ScopeStack;

    use super::*;

    #[test]
    fn every_rule_survives_the_trip_into_syntect() {
        for (name, palette) in [("dark", &GITHUB_DARK), ("light", &GITHUB_LIGHT)] {
            let parsed = Theme::from(palette).scopes.len();
            assert_eq!(
                parsed,
                palette.tokens.len(),
                "{name}: {} of {} scope selectors failed to parse, and a dropped rule is a token \
                 silently drawn in the foreground colour",
                palette.tokens.len() - parsed,
                palette.tokens.len()
            );
        }
    }

    #[test]
    fn a_comment_and_a_keyword_are_the_colours_github_gives_them() {
        let theme = Theme::from(&GITHUB_DARK);
        let highlighter = Highlighter::new(&theme);
        let colour_of = |scope: &str| {
            let mut stack = ScopeStack::new();
            stack.push(scope.parse().expect("a scope parses"));
            let style = highlighter.style_for_stack(stack.as_slice());
            format!(
                "#{:02x}{:02x}{:02x}",
                style.foreground.r, style.foreground.g, style.foreground.b
            )
        };

        assert_eq!(colour_of("comment.line.double-slash"), "#8b949e");
        assert_eq!(colour_of("keyword.control"), "#ff7b72");
        assert_eq!(colour_of("string.quoted.double"), "#a5d6ff");
        assert_eq!(colour_of("entity.name.function"), "#d2a8ff");
    }

    #[test]
    fn the_two_schemes_do_not_share_a_background() {
        assert_eq!(GITHUB_DARK.background, PaletteColour::from(0x0d1117));
        assert_eq!(GITHUB_LIGHT.background, PaletteColour::from(0xffffff));
    }

    #[cfg(feature = "syntaxes")]
    #[test]
    fn resolves_paths_tokens_and_aliases_including_ron() {
        assert_eq!(ResolvedGrammar::from(Path::new("lib.rs")).0.name, "Rust");
        assert_eq!(ResolvedGrammar::from(Path::new("mcp.ron")).0.name, "Rust");
        assert_eq!(
            ResolvedGrammar::from(Path::new("notes.xyzzy")).0.name,
            "Plain Text"
        );
        assert_eq!(ResolvedGrammar::from("ron").0.name, "Rust");
        assert_eq!(ResolvedGrammar::from("mjs").0.name, "JavaScript");
    }
}
