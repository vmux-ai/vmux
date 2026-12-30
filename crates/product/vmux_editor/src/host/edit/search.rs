use std::ops::Range;

pub struct Search {
    pub pattern: String,
    pub forward: bool,
    pub(crate) regex: regex::Regex,
}

pub(crate) struct TranslatedPattern(pub(crate) String);

impl From<&str> for TranslatedPattern {
    fn from(pattern: &str) -> Self {
        if let Some(rest) = pattern.strip_prefix("\\V") {
            return Self(regex::escape(rest));
        }
        if let Some(rest) = pattern.strip_prefix("\\v") {
            return Self(rest.replace("\\<", "\\b").replace("\\>", "\\b"));
        }

        let mut output = String::with_capacity(pattern.len() + 8);
        let mut chars = pattern.chars().peekable();
        while let Some(character) = chars.next() {
            if character != '\\' {
                if matches!(character, '+' | '?' | '(' | ')' | '{' | '}' | '|') {
                    output.push('\\');
                }
                output.push(character);
                continue;
            }
            match chars.next() {
                Some('<') | Some('>') => output.push_str("\\b"),
                Some(escaped @ ('+' | '?' | '(' | ')' | '{' | '}' | '|')) => output.push(escaped),
                Some('c') => output.insert_str(0, "(?i)"),
                Some('C') => {}
                Some('a') => output.push_str("[A-Za-z]"),
                Some('A') => output.push_str("[^A-Za-z]"),
                Some('l') => output.push_str("[a-z]"),
                Some('L') => output.push_str("[^a-z]"),
                Some('u') => output.push_str("[A-Z]"),
                Some('U') => output.push_str("[^A-Z]"),
                Some('d') => output.push_str("[0-9]"),
                Some('D') => output.push_str("[^0-9]"),
                Some('x') => output.push_str("[0-9A-Fa-f]"),
                Some('X') => output.push_str("[^0-9A-Fa-f]"),
                Some('o') => output.push_str("[0-7]"),
                Some('O') => output.push_str("[^0-7]"),
                Some('h') => output.push_str("[A-Za-z_]"),
                Some('H') => output.push_str("[^A-Za-z_]"),
                Some(other) => {
                    output.push('\\');
                    output.push(other);
                }
                None => output.push_str("\\\\"),
            }
        }
        Self(output)
    }
}

impl TryFrom<(&str, bool)> for Search {
    type Error = ();

    fn try_from((pattern, forward): (&str, bool)) -> Result<Self, Self::Error> {
        let regex = regex::Regex::new(&TranslatedPattern::from(pattern).0).map_err(|_| ())?;
        Ok(Self {
            pattern: pattern.to_string(),
            forward,
            regex,
        })
    }
}

pub(crate) struct SearchStep(pub(crate) Option<usize>);

impl From<(&[Range<usize>], usize, bool)> for SearchStep {
    fn from((matches, from, forward): (&[Range<usize>], usize, bool)) -> Self {
        if matches.is_empty() {
            return Self(None);
        }
        Self(if forward {
            matches
                .iter()
                .find(|range| range.start > from)
                .or_else(|| matches.first())
                .map(|range| range.start)
        } else {
            matches
                .iter()
                .rev()
                .find(|range| range.start < from)
                .or_else(|| matches.last())
                .map(|range| range.start)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magic_mode_flips_which_operators_need_a_backslash() {
        assert_eq!(TranslatedPattern::from("a\\+b").0, "a+b");
        assert_eq!(TranslatedPattern::from("a+b").0, "a\\+b");
        assert_eq!(TranslatedPattern::from("foo\\|bar").0, "foo|bar");
        assert_eq!(TranslatedPattern::from("a.c").0, "a.c");
    }

    #[test]
    fn word_boundaries_become_regex_boundaries() {
        assert_eq!(TranslatedPattern::from("\\<word\\>").0, "\\bword\\b");
    }

    #[test]
    fn very_nomagic_escapes_everything() {
        assert_eq!(TranslatedPattern::from("\\Va.c+").0, regex::escape("a.c+"));
    }

    #[test]
    fn very_magic_passes_operators_through() {
        assert_eq!(TranslatedPattern::from("\\v(a|b)+").0, "(a|b)+");
    }

    #[test]
    fn case_insensitive_flag_is_hoisted() {
        assert_eq!(TranslatedPattern::from("foo\\c").0, "(?i)foo");
    }

    #[test]
    fn character_class_aliases_translate_rather_than_leak() {
        assert_eq!(TranslatedPattern::from("\\a").0, "[A-Za-z]");
        assert_eq!(TranslatedPattern::from("\\l\\u").0, "[a-z][A-Z]");
        assert_eq!(TranslatedPattern::from("\\d\\x").0, "[0-9][0-9A-Fa-f]");
        assert_eq!(TranslatedPattern::from("\\h").0, "[A-Za-z_]");

        assert!(Search::try_from(("\\afoo", true)).is_ok());
        assert!(Search::try_from(("\\x2", true)).is_ok());
    }

    #[test]
    fn stepping_wraps_at_both_ends() {
        let m = [2..5, 10..12];
        assert_eq!(SearchStep::from((&m[..], 0, true)).0, Some(2));
        assert_eq!(SearchStep::from((&m[..], 2, true)).0, Some(10));
        assert_eq!(SearchStep::from((&m[..], 10, true)).0, Some(2));
        assert_eq!(SearchStep::from((&m[..], 12, false)).0, Some(10));
        assert_eq!(SearchStep::from((&m[..], 2, false)).0, Some(10));
        assert_eq!(SearchStep::from((&[][..], 0, true)).0, None);
    }

    #[test]
    fn an_invalid_pattern_yields_no_search() {
        assert!(Search::try_from(("\\v(unclosed", true)).is_err());
    }
}
