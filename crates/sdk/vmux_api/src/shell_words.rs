use std::mem;

use crate::command::ExploreStep;

pub(crate) struct ShellWords<'a>(pub(crate) &'a str);

impl TryFrom<ShellWords<'_>> for Vec<String> {
    type Error = ();

    fn try_from(input: ShellWords<'_>) -> Result<Self, Self::Error> {
        let mut words = Vec::new();
        let mut current = String::new();
        let mut in_word = false;
        let mut chars = input.0.chars();
        while let Some(ch) = chars.next() {
            match ch {
                c if c.is_ascii_whitespace() => {
                    if in_word {
                        words.push(mem::take(&mut current));
                        in_word = false;
                    }
                }
                '#' if !in_word => {
                    for next in chars.by_ref() {
                        if next == '\n' {
                            break;
                        }
                    }
                }
                '\'' => {
                    in_word = true;
                    let mut closed = false;
                    for next in chars.by_ref() {
                        if next == '\'' {
                            closed = true;
                            break;
                        }
                        current.push(next);
                    }
                    if !closed {
                        return Err(());
                    }
                }
                '"' => {
                    in_word = true;
                    let mut closed = false;
                    while let Some(next) = chars.next() {
                        match next {
                            '"' => {
                                closed = true;
                                break;
                            }
                            '\\' => match chars.next().ok_or(())? {
                                '\n' => {}
                                escaped @ ('$' | '`' | '"' | '\\') => current.push(escaped),
                                other => {
                                    current.push('\\');
                                    current.push(other);
                                }
                            },
                            other => current.push(other),
                        }
                    }
                    if !closed {
                        return Err(());
                    }
                }
                '\\' => match chars.next().ok_or(())? {
                    '\n' => {}
                    escaped => {
                        in_word = true;
                        current.push(escaped);
                    }
                },
                other => {
                    in_word = true;
                    current.push(other);
                }
            }
        }
        if in_word {
            words.push(current);
        }
        Ok(words)
    }
}

pub(crate) struct ProgramInvocation<'a> {
    pub(crate) program: &'a str,
    pub(crate) words: &'a [String],
}

impl TryFrom<ProgramInvocation<'_>> for Vec<ExploreStep> {
    type Error = ();

    fn try_from(invocation: ProgramInvocation<'_>) -> Result<Self, Self::Error> {
        const FLAGS: &[&str] = &[
            "-g",
            "--glob",
            "-t",
            "--type",
            "-m",
            "--max-count",
            "-A",
            "-B",
            "-C",
            "-e",
            "-f",
        ];
        let mut positional = Vec::new();
        let mut skip = false;
        for word in &invocation.words[1..] {
            if skip {
                skip = false;
            } else if FLAGS.contains(&word.as_str()) {
                skip = true;
            } else if !word.starts_with('-') {
                positional.push(word.clone());
            }
        }
        let mut steps = Vec::new();
        match invocation.program {
            "rg" if invocation.words.iter().any(|word| word == "--files") => {
                steps.push(ExploreStep::List {
                    path: positional.first().cloned().unwrap_or_else(|| ".".into()),
                })
            }
            "rg" | "grep" => {
                let query = positional.first().ok_or(())?.clone();
                let path = positional
                    .get(1..)
                    .filter(|p| !p.is_empty())
                    .map_or_else(|| ".".into(), |p| p.join(" "));
                steps.push(ExploreStep::Search { query, path });
            }
            "cat" | "bat" => {
                for path in positional {
                    steps.push(ExploreStep::Read { path });
                }
            }
            "sed" => {
                let first = usize::from(
                    !invocation
                        .words
                        .iter()
                        .any(|w| matches!(w.as_str(), "-e" | "-f")),
                );
                for path in positional.iter().skip(first) {
                    steps.push(ExploreStep::Read { path: path.clone() });
                }
            }
            "head" | "tail"
                if positional
                    .iter()
                    .any(|w| w.contains('/') || w.contains('.')) =>
            {
                steps.push(ExploreStep::Read {
                    path: positional.last().ok_or(())?.clone(),
                });
            }
            "ls" | "find" => steps.push(ExploreStep::List {
                path: positional.first().cloned().unwrap_or_else(|| ".".into()),
            }),
            "head" | "tail" | "sort" | "uniq" | "cut" | "wc" => {}
            _ => return Err(()),
        }
        Ok(steps)
    }
}

#[cfg(test)]
mod tests {
    use super::ShellWords;

    #[test]
    fn splits_posix_quoted_escaped_and_commented_words() {
        let cases: &[(&str, Option<&[&str]>)] = &[
            ("", Some(&[])),
            ("   \t\n ", Some(&[])),
            ("foo$baz", Some(&["foo$baz"])),
            ("foo baz", Some(&["foo", "baz"])),
            ("foo\"bar\"baz", Some(&["foobarbaz"])),
            ("foo \"bar\"baz", Some(&["foo", "barbaz"])),
            ("   foo \nbar", Some(&["foo", "bar"])),
            ("foo\\\nbar", Some(&["foobar"])),
            ("\"foo\\\nbar\"", Some(&["foobar"])),
            ("'baz\\$b'", Some(&["baz\\$b"])),
            (
                "sed -i '' 's/old/new/'",
                Some(&["sed", "-i", "", "s/old/new/"]),
            ),
            (
                "echo \"a\\\"b\\\\c\\$d\\`e\\nf\"",
                Some(&["echo", "a\"b\\c$d`e\\nf"]),
            ),
            ("foo #bar\nbaz", Some(&["foo", "baz"])),
            ("foo #bar", Some(&["foo"])),
            ("foo#bar", Some(&["foo#bar"])),
            ("'\\n'", Some(&["\\n"])),
            ("'\\\\n'", Some(&["\\\\n"])),
            ("'baz\\\''", None),
            ("\\", None),
            ("\"\\", None),
            ("'\\", None),
            ("\"", None),
            ("'", None),
            ("foo\"#bar", None),
        ];

        for &(input, expected) in cases {
            let expected = expected.map(|items| {
                items
                    .iter()
                    .map(|item| (*item).to_string())
                    .collect::<Vec<_>>()
            });
            assert_eq!(
                Vec::<String>::try_from(ShellWords(input)).ok(),
                expected,
                "input: {input:?}"
            );
        }
    }
}
