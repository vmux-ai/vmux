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
            other => Err(TypegenError::from(format!(
                "unsupported serde rename_all convention `{other}`"
            ))),
        }
    }
}

impl CaseConvention {
    pub fn apply(self, ident: &str) -> String {
        let raw = ident.strip_prefix("r#").unwrap_or(ident);
        if self == Self::Lower {
            return raw.to_ascii_lowercase();
        }
        if self == Self::Upper {
            return raw.to_ascii_uppercase();
        }
        let chars: Vec<char> = raw.chars().collect();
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
        let mut out = String::new();
        match self {
            Self::Pascal | Self::Camel => {
                let lower_first = self == Self::Camel;
                for (index, word) in words.iter().enumerate() {
                    if lower_first && index == 0 {
                        out.push_str(&word.to_ascii_lowercase());
                        continue;
                    }
                    let mut word_chars = word.chars();
                    if let Some(first) = word_chars.next() {
                        out.push(first.to_ascii_uppercase());
                        for ch in word_chars {
                            out.push(ch.to_ascii_lowercase());
                        }
                    }
                }
            }
            Self::Snake | Self::ScreamingSnake | Self::Kebab | Self::ScreamingKebab => {
                let separator = if matches!(self, Self::Snake | Self::ScreamingSnake) {
                    '_'
                } else {
                    '-'
                };
                let upper = matches!(self, Self::ScreamingSnake | Self::ScreamingKebab);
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
            }
            Self::Lower | Self::Upper => {}
        }
        out
    }

    pub(crate) fn inferred_event_id(ident: &str, version: u16) -> String {
        let snake = Self::Snake.apply(ident);
        let stem = snake
            .strip_suffix("_request")
            .or_else(|| snake.strip_suffix("_event"))
            .unwrap_or(&snake);
        format!("{stem}@{version}")
    }
}
