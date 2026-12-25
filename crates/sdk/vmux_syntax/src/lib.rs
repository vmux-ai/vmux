#[cfg(feature = "syntaxes")]
use std::path::Path;
use std::sync::OnceLock;

pub use dark::GITHUB_DARK;
pub use highlight::HighlightSpan;
pub use light::GITHUB_LIGHT;
use syntect::highlighting::{
    Color, FontStyle, ScopeSelectors, StyleModifier, Theme, ThemeItem, ThemeSettings,
};
#[cfg(feature = "syntaxes")]
use syntect::parsing::{SyntaxReference, SyntaxSet};

mod dark;
mod highlight;
mod light;

#[derive(Clone, Copy)]
struct Token {
    scope: &'static str,
    colour: PaletteColour,
    style: FontStyle,
}

#[derive(Clone, Copy)]
pub struct Palette {
    background: PaletteColour,
    foreground: PaletteColour,
    selection: PaletteColour,
    line_highlight: PaletteColour,
    caret: PaletteColour,
    ansi: [PaletteColour; 16],
    tokens: &'static [Token],
}

impl Palette {
    pub fn for_scheme(dark: bool) -> Self {
        if dark { GITHUB_DARK } else { GITHUB_LIGHT }
    }

    pub fn cached_theme(dark: bool) -> &'static Theme {
        static DARK: OnceLock<Theme> = OnceLock::new();
        static LIGHT: OnceLock<Theme> = OnceLock::new();
        if dark {
            DARK.get_or_init(|| GITHUB_DARK.theme())
        } else {
            LIGHT.get_or_init(|| GITHUB_LIGHT.theme())
        }
    }

    #[cfg(feature = "syntaxes")]
    pub fn syntax_set() -> &'static SyntaxSet {
        static SET: OnceLock<SyntaxSet> = OnceLock::new();
        SET.get_or_init(two_face::syntax::extra_newlines)
    }

    #[cfg(feature = "syntaxes")]
    pub fn syntax_for_path(path: &Path) -> &'static SyntaxReference {
        let syntaxes = Self::syntax_set();
        path.extension()
            .and_then(|ext| ext.to_str())
            .and_then(|ext| {
                syntaxes.find_syntax_by_extension(ext).or_else(|| {
                    Self::extension_alias(ext)
                        .and_then(|mapped| syntaxes.find_syntax_by_extension(mapped))
                })
            })
            .unwrap_or_else(|| syntaxes.find_syntax_plain_text())
    }

    #[cfg(feature = "syntaxes")]
    pub fn syntax_for_token(token: &str) -> &'static SyntaxReference {
        let syntaxes = Self::syntax_set();
        let alias = Self::extension_alias(token);
        syntaxes
            .find_syntax_by_token(token)
            .or_else(|| syntaxes.find_syntax_by_extension(token))
            .or_else(|| alias.and_then(|mapped| syntaxes.find_syntax_by_token(mapped)))
            .or_else(|| alias.and_then(|mapped| syntaxes.find_syntax_by_extension(mapped)))
            .unwrap_or_else(|| syntaxes.find_syntax_plain_text())
    }

    #[cfg(feature = "syntaxes")]
    fn extension_alias(token: &str) -> Option<&'static str> {
        if token.eq_ignore_ascii_case("ron") {
            Some("rs")
        } else if token.eq_ignore_ascii_case("mjs") || token.eq_ignore_ascii_case("cjs") {
            Some("js")
        } else {
            None
        }
    }

    pub fn theme(&self) -> Theme {
        let settings = ThemeSettings {
            background: Some(self.background.syntect()),
            foreground: Some(self.foreground.syntect()),
            selection: Some(self.selection.syntect()),
            line_highlight: Some(self.line_highlight.syntect()),
            caret: Some(self.caret.syntect()),
            ..Default::default()
        };

        let mut scopes = Vec::with_capacity(self.tokens.len());
        for token in self.tokens {
            if let Some(item) = token.theme_item() {
                scopes.push(item);
            }
        }

        Theme {
            name: None,
            author: None,
            settings,
            scopes,
        }
    }

    pub fn foreground_rgb(&self) -> [u8; 3] {
        self.foreground.rgb()
    }

    pub fn ansi(&self) -> [PaletteColour; 16] {
        self.ansi
    }
}

impl Token {
    fn theme_item(self) -> Option<ThemeItem> {
        let Ok(scope) = self.scope.parse::<ScopeSelectors>() else {
            return None;
        };
        Some(ThemeItem {
            scope,
            style: StyleModifier {
                foreground: Some(self.colour.syntect()),
                background: None,
                font_style: Some(self.style),
            },
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaletteColour([u8; 3]);

impl PaletteColour {
    const fn hex(value: u32) -> Self {
        Self([
            ((value >> 16) & 0xff) as u8,
            ((value >> 8) & 0xff) as u8,
            (value & 0xff) as u8,
        ])
    }

    pub const fn rgb(self) -> [u8; 3] {
        self.0
    }

    const fn syntect(self) -> Color {
        Color {
            r: self.0[0],
            g: self.0[1],
            b: self.0[2],
            a: 0xff,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use syntect::highlighting::Highlighter;
    use syntect::parsing::ScopeStack;

    #[test]
    fn every_rule_survives_the_trip_into_syntect() {
        for (name, palette) in [("dark", &GITHUB_DARK), ("light", &GITHUB_LIGHT)] {
            let parsed = palette.theme().scopes.len();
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
        let theme = GITHUB_DARK.theme();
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
        assert_eq!(GITHUB_DARK.background, PaletteColour::hex(0x0d1117));
        assert_eq!(GITHUB_LIGHT.background, PaletteColour::hex(0xffffff));
    }

    #[cfg(feature = "syntaxes")]
    #[test]
    fn resolves_paths_tokens_and_aliases_including_ron() {
        assert_eq!(Palette::syntax_for_path(Path::new("lib.rs")).name, "Rust");
        assert_eq!(Palette::syntax_for_path(Path::new("mcp.ron")).name, "Rust");
        assert_eq!(
            Palette::syntax_for_path(Path::new("notes.xyzzy")).name,
            "Plain Text"
        );
        assert_eq!(Palette::syntax_for_token("ron").name, "Rust");
        assert_eq!(Palette::syntax_for_token("mjs").name, "JavaScript");
    }
}
