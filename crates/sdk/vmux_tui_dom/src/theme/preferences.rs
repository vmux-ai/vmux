use serde::{Deserialize, Serialize};

use super::{BarPosition, ThemePreset};

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct StoredPreferences {
    #[serde(default)]
    pub(crate) theme: String,
    #[serde(default)]
    pub(crate) bar_position: BarPosition,
    #[serde(default)]
    pub(crate) sidebar_width: Option<u16>,
}

pub(crate) struct SharedSettings<'a>(&'a str);

impl<'a> SharedSettings<'a> {
    pub(crate) fn new(source: &'a str) -> Self {
        Self(source)
    }

    pub(crate) fn parse(&self) -> Option<ThemePreset> {
        let terminal_block = Self::extract_balanced(self.0, "terminal:", '(', ')');
        let preset = terminal_block.and_then(|block| {
            let target = Self::extract_ron_string(block, "default_theme:").unwrap_or("default");
            let themes = Self::extract_balanced(block, "themes:", '[', ']')?;
            Self::extract_theme_scheme(themes, target)
                .or_else(|| Self::extract_theme_scheme(themes, "default"))
                .or_else(|| Self::extract_ron_string(themes, "color_scheme:"))
                .and_then(ThemePreset::parse)
        });
        let mode = Self::extract_balanced(self.0, "appearance:", '(', ')')
            .and_then(|block| Self::extract_ron_ident(block, "mode:"));
        match (preset, mode) {
            (Some(p), Some("light")) => Some(p.for_scheme(true)),
            (Some(p), Some("dark")) => Some(p.for_scheme(false)),
            (Some(p), _) => Some(p),
            (None, Some("light")) => Some(ThemePreset::default().for_scheme(true)),
            (None, Some("dark")) => Some(ThemePreset::default().for_scheme(false)),
            (None, _) => None,
        }
    }

    fn extract_theme_scheme(themes: &'a str, target_name: &str) -> Option<&'a str> {
        let mut cursor = themes;
        while let Some(open) = cursor.find('(') {
            let entry = Self::take_balanced(cursor.get(open..)?, '(', ')')?;
            if Self::extract_ron_string(entry, "name:") == Some(target_name)
                && let Some(scheme) = Self::extract_ron_string(entry, "color_scheme:")
            {
                return Some(scheme);
            }
            cursor = cursor.get(open + entry.len()..).unwrap_or_default();
        }
        None
    }

    fn extract_balanced(source: &'a str, key: &str, open: char, close: char) -> Option<&'a str> {
        let idx = source.find(key)?;
        let rest = source.get(idx + key.len()..)?.trim_start();
        if !rest.starts_with(open) {
            return None;
        }
        Self::take_balanced(rest, open, close)
    }

    fn take_balanced(source: &str, open: char, close: char) -> Option<&str> {
        let mut depth = 0usize;
        let mut in_string = false;
        let mut escaped = false;
        for (idx, ch) in source.char_indices() {
            if in_string {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_string = false;
                }
                continue;
            }
            if ch == '"' {
                in_string = true;
            } else if ch == open {
                depth += 1;
            } else if ch == close {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return source.get(..idx + ch.len_utf8());
                }
            }
        }
        None
    }

    fn extract_ron_string(source: &'a str, key: &str) -> Option<&'a str> {
        let idx = source.find(key)?;
        let rest = source.get(idx + key.len()..)?.trim_start();
        let after_quote = rest.strip_prefix('"')?;
        let (value, _) = after_quote.split_once('"')?;
        Some(value)
    }

    fn extract_ron_ident(source: &'a str, key: &str) -> Option<&'a str> {
        let idx = source.find(key)?;
        let rest = source
            .get(idx + key.len()..)?
            .trim_start()
            .trim_start_matches('"');
        let end = rest
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
            .unwrap_or(rest.len());
        let token = rest.get(..end)?;
        (!token.is_empty()).then_some(token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_settings_resolves_default_theme_and_appearance_mode() {
        let ron = r#"(
            terminal: (
                default_theme: "work",
                themes: [
                    (name: "default", color_scheme: "tokyo-night"),
                    (name: "work", color_scheme: "nord", font_size: 12.0),
                ],
            ),
        )"#;
        assert_eq!(SharedSettings::new(ron).parse(), Some(ThemePreset::Nord));
        let light = r#"(
            appearance: (mode: light),
            terminal: (themes: [(name: "default", color_scheme: "catppuccin-mocha")]),
        )"#;
        assert_eq!(
            SharedSettings::new(light).parse(),
            Some(ThemePreset::CatppuccinLatte)
        );
        let fallback_light = "(appearance: (mode: light))";
        assert_eq!(
            SharedSettings::new(fallback_light).parse(),
            Some(ThemePreset::GithubLight)
        );
        assert_eq!(SharedSettings::new("()").parse(), None);
    }
}
