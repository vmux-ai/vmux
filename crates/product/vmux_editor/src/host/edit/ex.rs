use crate::edit::command::{EditCommand, Motion};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExCommand {
    Write,
    WriteQuit,
    Quit {
        force: bool,
    },
    NoHighlight,
    Goto(usize),
    Delete(ExRange),
    Yank(ExRange),
    Substitute {
        range: ExRange,
        pattern: String,
        replacement: String,
        all: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ExRange {
    #[default]
    CurrentLine,
    WholeFile,
    Selection,
    Lines(usize, usize),
}

struct RangeSplit<'a>(Option<ExRange>, &'a str);

impl<'a> From<&'a str> for RangeSplit<'a> {
    fn from(input: &'a str) -> Self {
        if let Some(rest) = input.strip_prefix('%') {
            return Self(Some(ExRange::WholeFile), rest);
        }
        if let Some(rest) = input.strip_prefix("'<,'>") {
            return Self(Some(ExRange::Selection), rest);
        }
        let digits: String = input.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            return Self(None, input);
        }
        let rest = input.get(digits.len()..).unwrap_or("");
        let Some(first) = digits.parse::<usize>().ok().map(|n| n.saturating_sub(1)) else {
            return Self(None, input);
        };
        if let Some(after) = rest.strip_prefix(',') {
            let second: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Some(last) = second.parse::<usize>().ok().map(|n| n.saturating_sub(1)) {
                let tail = after.get(second.len()..).unwrap_or("");
                return Self(Some(ExRange::Lines(first, last)), tail);
            }
        }
        Self(Some(ExRange::Lines(first, first)), rest)
    }
}

impl TryFrom<&str> for ExCommand {
    type Error = ();

    fn try_from(input: &str) -> Result<Self, Self::Error> {
        let input = input.trim();
        if input.is_empty() {
            return Err(());
        }
        let RangeSplit(range, rest) = RangeSplit::from(input);
        let rest = rest.trim();

        if rest.is_empty() {
            return match range {
                Some(ExRange::Lines(line, _)) => Ok(Self::Goto(line)),
                _ => Err(()),
            };
        }

        let range = range.unwrap_or_default();
        if let Some(body) = rest.strip_prefix("s").filter(|b| !b.is_empty())
            && !body.starts_with(|c: char| c.is_alphanumeric())
        {
            let mut chars = body.chars();
            let delim = chars.next().ok_or(())?;
            let mut parts = vec![String::new()];
            let mut escaped = false;
            for c in chars {
                if escaped {
                    if c != delim {
                        parts.last_mut().ok_or(())?.push('\\');
                    }
                    parts.last_mut().ok_or(())?.push(c);
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == delim {
                    if parts.len() == 3 {
                        break;
                    }
                    parts.push(String::new());
                } else {
                    parts.last_mut().ok_or(())?.push(c);
                }
            }
            while parts.len() < 3 {
                parts.push(String::new());
            }
            return Ok(Self::Substitute {
                range,
                pattern: parts[0].clone(),
                replacement: parts[1].clone(),
                all: parts[2].contains('g'),
            });
        }

        match rest {
            "w" | "write" => Ok(Self::Write),
            "wq" | "x" | "xit" => Ok(Self::WriteQuit),
            "q" | "quit" => Ok(Self::Quit { force: false }),
            "q!" | "quit!" => Ok(Self::Quit { force: true }),
            "noh" | "nohl" | "nohlsearch" => Ok(Self::NoHighlight),
            "d" | "delete" => Ok(Self::Delete(range)),
            "y" | "yank" => Ok(Self::Yank(range)),
            _ => Err(()),
        }
    }
}

impl From<ExCommand> for Vec<EditCommand> {
    fn from(command: ExCommand) -> Self {
        match command {
            ExCommand::Write | ExCommand::WriteQuit => vec![EditCommand::Save],
            ExCommand::Quit { .. } => Vec::new(),
            ExCommand::NoHighlight => vec![EditCommand::ClearSearchHighlight],
            ExCommand::Goto(line) => vec![EditCommand::Move(Motion::GotoLine(line as u32))],
            ExCommand::Delete(range) => vec![EditCommand::ExDelete(range)],
            ExCommand::Yank(range) => vec![EditCommand::ExYank(range)],
            ExCommand::Substitute { pattern, .. } if pattern.is_empty() => Vec::new(),
            ExCommand::Substitute {
                range,
                pattern,
                replacement,
                all,
            } => vec![EditCommand::Substitute {
                range,
                pattern,
                replacement,
                all,
            }],
        }
    }
}

pub struct ExLineEdits(pub Vec<EditCommand>);

impl From<&str> for ExLineEdits {
    fn from(line: &str) -> Self {
        let Ok(command) = ExCommand::try_from(line) else {
            return Self(Vec::new());
        };
        Self(Vec::from(command))
    }
}

#[cfg(test)]
impl ExCommand {
    fn parse(input: &str) -> Option<Self> {
        Self::try_from(input).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_commands() {
        assert_eq!(ExCommand::parse("w"), Some(ExCommand::Write));
        assert_eq!(ExCommand::parse("wq"), Some(ExCommand::WriteQuit));
        assert_eq!(
            ExCommand::parse("q"),
            Some(ExCommand::Quit { force: false })
        );
        assert_eq!(
            ExCommand::parse("q!"),
            Some(ExCommand::Quit { force: true })
        );
        assert_eq!(ExCommand::parse("noh"), Some(ExCommand::NoHighlight));
        assert_eq!(ExCommand::parse("bogus"), None);
        assert_eq!(ExCommand::parse(""), None);
    }

    #[test]
    fn a_bare_number_is_a_goto() {
        assert_eq!(ExCommand::parse("42"), Some(ExCommand::Goto(41)));
        assert_eq!(ExCommand::parse("1"), Some(ExCommand::Goto(0)));
    }

    #[test]
    fn substitute_parses_pattern_replacement_and_flags() {
        assert_eq!(
            ExCommand::parse("%s/foo/bar/g"),
            Some(ExCommand::Substitute {
                range: ExRange::WholeFile,
                pattern: "foo".into(),
                replacement: "bar".into(),
                all: true,
            })
        );
        assert_eq!(
            ExCommand::parse("s/foo/bar"),
            Some(ExCommand::Substitute {
                range: ExRange::CurrentLine,
                pattern: "foo".into(),
                replacement: "bar".into(),
                all: false,
            })
        );
    }

    #[test]
    fn substitute_accepts_a_line_range_and_a_selection() {
        assert_eq!(
            ExCommand::parse("2,5s/a/b/"),
            Some(ExCommand::Substitute {
                range: ExRange::Lines(1, 4),
                pattern: "a".into(),
                replacement: "b".into(),
                all: false,
            })
        );
        assert_eq!(
            ExCommand::parse("'<,'>s/a/b/"),
            Some(ExCommand::Substitute {
                range: ExRange::Selection,
                pattern: "a".into(),
                replacement: "b".into(),
                all: false,
            })
        );
    }

    #[test]
    fn an_escaped_delimiter_stays_in_the_pattern() {
        assert_eq!(
            ExCommand::parse("s/a\\/b/c/"),
            Some(ExCommand::Substitute {
                range: ExRange::CurrentLine,
                pattern: "a/b".into(),
                replacement: "c".into(),
                all: false,
            })
        );
    }

    #[test]
    fn a_non_slash_delimiter_works() {
        assert_eq!(
            ExCommand::parse("s#a#b#g"),
            Some(ExCommand::Substitute {
                range: ExRange::CurrentLine,
                pattern: "a".into(),
                replacement: "b".into(),
                all: true,
            })
        );
    }

    #[test]
    fn ranged_delete_and_yank() {
        assert_eq!(
            ExCommand::parse("%d"),
            Some(ExCommand::Delete(ExRange::WholeFile))
        );
        assert_eq!(
            ExCommand::parse("3,4y"),
            Some(ExCommand::Yank(ExRange::Lines(2, 3)))
        );
    }

    #[test]
    fn a_word_starting_with_s_is_not_a_substitute() {
        assert_eq!(ExCommand::parse("sort"), None);
    }

    #[test]
    fn a_line_reaches_the_editor_without_a_keymap() {
        assert_eq!(ExLineEdits::from("w").0, vec![EditCommand::Save]);
        assert_eq!(ExLineEdits::from("q").0, Vec::new());
        assert_eq!(ExLineEdits::from("bogus").0, Vec::new());
        assert_eq!(
            ExLineEdits::from("noh").0,
            vec![EditCommand::ClearSearchHighlight]
        );
        assert_eq!(
            ExLineEdits::from("12").0,
            vec![EditCommand::Move(Motion::GotoLine(11))]
        );
        assert_eq!(
            ExLineEdits::from("%s/a/b/g").0,
            vec![EditCommand::Substitute {
                range: ExRange::WholeFile,
                pattern: "a".into(),
                replacement: "b".into(),
                all: true,
            }]
        );
    }

    #[test]
    fn a_substitute_with_no_pattern_leaves_the_buffer_alone() {
        assert_eq!(ExLineEdits::from("s/").0, Vec::new());
        assert_eq!(ExLineEdits::from("%s//x/g").0, Vec::new());
    }
}
