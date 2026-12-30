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

pub(crate) struct RenamedIdent(pub(crate) String);

impl From<(CaseConvention, &str)> for RenamedIdent {
    fn from((convention, ident): (CaseConvention, &str)) -> Self {
        let raw = ident.strip_prefix("r#").unwrap_or(ident);
        if convention == CaseConvention::Lower {
            return Self(raw.to_ascii_lowercase());
        }
        if convention == CaseConvention::Upper {
            return Self(raw.to_ascii_uppercase());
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
        match convention {
            CaseConvention::Pascal | CaseConvention::Camel => {
                let lower_first = convention == CaseConvention::Camel;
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
            CaseConvention::Snake
            | CaseConvention::ScreamingSnake
            | CaseConvention::Kebab
            | CaseConvention::ScreamingKebab => {
                let separator = if matches!(
                    convention,
                    CaseConvention::Snake | CaseConvention::ScreamingSnake
                ) {
                    '_'
                } else {
                    '-'
                };
                let upper = matches!(
                    convention,
                    CaseConvention::ScreamingSnake | CaseConvention::ScreamingKebab
                );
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
            CaseConvention::Lower | CaseConvention::Upper => {}
        }
        Self(out)
    }
}

pub(crate) struct InferredEventId(pub(crate) String);

impl From<(&str, u16)> for InferredEventId {
    fn from((ident, version): (&str, u16)) -> Self {
        let snake = RenamedIdent::from((CaseConvention::Snake, ident)).0;
        let stem = snake
            .strip_suffix("_request")
            .or_else(|| snake.strip_suffix("_event"))
            .unwrap_or(&snake);
        Self(format!("{stem}@{version}"))
    }
}
