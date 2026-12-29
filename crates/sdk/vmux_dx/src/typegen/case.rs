use std::mem;

use crate::typegen::TypegenError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaseConvention {
    Lower,
    Upper,
    Pascal,
    Camel,
    Snake,
    ScreamingSnake,
    Kebab,
    ScreamingKebab,
}

impl TryFrom<&str> for CaseConvention {
    type Error = TypegenError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value {
            "lowercase" => Ok(Self::Lower),
            "UPPERCASE" => Ok(Self::Upper),
            "PascalCase" => Ok(Self::Pascal),
            "camelCase" => Ok(Self::Camel),
            "snake_case" => Ok(Self::Snake),
            "SCREAMING_SNAKE_CASE" => Ok(Self::ScreamingSnake),
            "kebab-case" => Ok(Self::Kebab),
            "SCREAMING-KEBAB-CASE" => Ok(Self::ScreamingKebab),
            other => Err(TypegenError::new(format!(
                "unsupported serde rename_all convention `{other}`"
            ))),
        }
    }
}

impl CaseConvention {
    pub fn apply(self, ident: &str) -> String {
        let raw = ident.strip_prefix("r#").unwrap_or(ident);
        match self {
            Self::Lower => raw.to_ascii_lowercase(),
            Self::Upper => raw.to_ascii_uppercase(),
            Self::Pascal => Self::join_pascal(&Self::split_words(raw), false),
            Self::Camel => Self::join_pascal(&Self::split_words(raw), true),
            Self::Snake => Self::join_delimited(&Self::split_words(raw), '_', false),
            Self::ScreamingSnake => Self::join_delimited(&Self::split_words(raw), '_', true),
            Self::Kebab => Self::join_delimited(&Self::split_words(raw), '-', false),
            Self::ScreamingKebab => Self::join_delimited(&Self::split_words(raw), '-', true),
        }
    }

    pub(crate) fn inferred_event_id(ident: &str, version: u16) -> String {
        let snake = Self::Snake.apply(ident);
        let stem = snake
            .strip_suffix("_request")
            .or_else(|| snake.strip_suffix("_event"))
            .unwrap_or(&snake);
        format!("{stem}@{version}")
    }

    fn split_words(input: &str) -> Vec<String> {
        let chars: Vec<char> = input.chars().collect();
        let mut words = Vec::new();
        let mut current = String::new();
        for (index, &ch) in chars.iter().enumerate() {
            if ch == '_' || ch == '-' {
                if !current.is_empty() {
                    words.push(mem::take(&mut current));
                }
                continue;
            }
            let prev = index.checked_sub(1).and_then(|i| chars.get(i).copied());
            let next = chars.get(index + 1).copied();
            let boundary = match prev {
                Some(prev) if prev.is_ascii_lowercase() && ch.is_ascii_uppercase() => true,
                Some(prev)
                    if prev.is_ascii_uppercase()
                        && ch.is_ascii_uppercase()
                        && next.is_some_and(|n| n.is_ascii_lowercase()) =>
                {
                    true
                }
                Some(prev) if prev.is_ascii_digit() && ch.is_ascii_uppercase() => true,
                _ => false,
            };
            if boundary && !current.is_empty() {
                words.push(mem::take(&mut current));
            }
            current.push(ch);
        }
        if !current.is_empty() {
            words.push(current);
        }
        words
    }

    fn join_pascal(words: &[String], lower_first: bool) -> String {
        let mut out = String::new();
        for (index, word) in words.iter().enumerate() {
            if lower_first && index == 0 {
                out.push_str(&word.to_ascii_lowercase());
                continue;
            }
            let mut chars = word.chars();
            if let Some(first) = chars.next() {
                out.push(first.to_ascii_uppercase());
                for ch in chars {
                    out.push(ch.to_ascii_lowercase());
                }
            }
        }
        out
    }

    fn join_delimited(words: &[String], separator: char, upper: bool) -> String {
        let mut out = String::new();
        for (index, word) in words.iter().enumerate() {
            if index > 0 {
                out.push(separator);
            }
            if upper {
                out.push_str(&word.to_ascii_uppercase());
            } else {
                out.push_str(&word.to_ascii_lowercase());
            }
        }
        out
    }
}
