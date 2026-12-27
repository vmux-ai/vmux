use std::mem;

pub(super) struct CommandArgs<'a>(pub(super) &'a str);

impl TryFrom<CommandArgs<'_>> for Vec<String> {
    type Error = ();

    fn try_from(input: CommandArgs<'_>) -> Result<Self, Self::Error> {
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

#[cfg(test)]
mod tests {
    use super::CommandArgs;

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
                Vec::<String>::try_from(CommandArgs(input)).ok(),
                expected,
                "input: {input:?}"
            );
        }
    }
}
