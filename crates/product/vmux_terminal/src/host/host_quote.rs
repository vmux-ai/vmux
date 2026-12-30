use std::fmt::{self, Write};

pub struct HostQuote<'a> {
    pub host_shell: &'a str,
    pub interpreter: &'a str,
    pub script: &'a str,
}

impl From<&HostQuote<'_>> for &'static str {
    fn from(quote: &HostQuote<'_>) -> Self {
        let mut tokens = quote.interpreter.split_whitespace();
        let Some(mut program) = tokens.next() else {
            return "-c";
        };
        if program.rsplit('/').next() == Some("env") {
            let mut found = None;
            while let Some(token) = tokens.next() {
                if token == "--" {
                    found = tokens.next();
                    break;
                }
                if matches!(token, "-u" | "-C" | "--unset" | "--chdir") {
                    let _ = tokens.next();
                    continue;
                }
                if token.starts_with('-') || (token.contains('=') && !token.starts_with('=')) {
                    continue;
                }
                found = Some(token);
                break;
            }
            program = found.unwrap_or(program);
        }
        match program.rsplit('/').next().unwrap_or(program) {
            "node" | "nodejs" | "bun" | "ruby" | "perl" => "-e",
            "deno" => "eval",
            "php" => "-r",
            _ => "-c",
        }
    }
}

impl fmt::Display for HostQuote<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let base = self
            .host_shell
            .rsplit('/')
            .next()
            .unwrap_or(self.host_shell)
            .trim()
            .to_ascii_lowercase();
        let write_printf = |f: &mut fmt::Formatter<'_>, text: &str| -> fmt::Result {
            for c in text.chars() {
                match c {
                    '\'' => f.write_str("'\\''")?,
                    '\\' => f.write_str("\\\\")?,
                    '%' => f.write_str("%%")?,
                    '\n' => f.write_str("\\n")?,
                    '\r' => f.write_str("\\r")?,
                    '\t' => f.write_str("\\t")?,
                    c if c.is_ascii_control() => write!(f, "\\{:03o}", c as u32)?,
                    _ => f.write_char(c)?,
                }
            }
            Ok(())
        };
        match base.as_str() {
            "nu" | "nushell" => {
                f.write_char('"')?;
                for c in self.script.chars() {
                    match c {
                        '\\' => f.write_str("\\\\")?,
                        '"' => f.write_str("\\\"")?,
                        '\n' => f.write_str("\\n")?,
                        '\r' => f.write_str("\\r")?,
                        '\t' => f.write_str("\\t")?,
                        c if c.is_ascii_control() => write!(f, "\\u{{{:x}}}", c as u32)?,
                        _ => f.write_char(c)?,
                    }
                }
                f.write_char('"')
            }
            "fish" => {
                f.write_char('\'')?;
                for c in self.script.chars() {
                    match c {
                        '\\' => f.write_str("\\\\")?,
                        '\'' => f.write_str("\\'")?,
                        '\n' => f.write_str("'\\n'")?,
                        '\r' => f.write_str("'\\r'")?,
                        '\t' => f.write_str("'\\t'")?,
                        c if c.is_ascii_control() => write!(f, "'\\x{:02x}'", c as u32)?,
                        _ => f.write_char(c)?,
                    }
                }
                f.write_char('\'')
            }
            "sh" | "dash" | "ash" if self.script.ends_with('\n') => write_printf(f, self.script),
            "sh" | "dash" | "ash" if !self.script.chars().any(|c| c.is_ascii_control()) => {
                f.write_char('\'')?;
                for c in self.script.chars() {
                    match c {
                        '\'' => f.write_str("'\\''")?,
                        _ => f.write_char(c)?,
                    }
                }
                f.write_char('\'')
            }
            "sh" | "dash" | "ash" => {
                f.write_str("\"$(printf -- '")?;
                write_printf(f, self.script)?;
                f.write_str("')\"")
            }
            _ => {
                f.write_str("$'")?;
                for c in self.script.chars() {
                    match c {
                        '\\' => f.write_str("\\\\")?,
                        '\'' => f.write_str("\\'")?,
                        '\n' => f.write_str("\\n")?,
                        '\r' => f.write_str("\\r")?,
                        '\t' => f.write_str("\\t")?,
                        c if c.is_ascii_control() => write!(f, "\\x{:02x}", c as u32)?,
                        _ => f.write_char(c)?,
                    }
                }
                f.write_char('\'')
            }
        }
    }
}

impl TryFrom<HostQuote<'_>> for String {
    type Error = String;

    fn try_from(quote: HostQuote<'_>) -> Result<Self, Self::Error> {
        let named = quote.interpreter.trim();
        let plain = named
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | '+' | ' '));
        if named.is_empty() || !plain {
            return Err(format!(
                "run.shell is not a plain program name: {}",
                quote.interpreter
            ));
        }
        let eval = <&str>::from(&quote);
        let base = quote
            .host_shell
            .rsplit('/')
            .next()
            .unwrap_or(quote.host_shell)
            .trim()
            .to_ascii_lowercase();
        if matches!(base.as_str(), "sh" | "dash" | "ash") && quote.script.ends_with('\n') {
            return Ok(format!(
                "(_vmux_s=$(printf -- '{quote}x'); {named} {eval} \"${{_vmux_s%x}}\")"
            ));
        }
        Ok(format!("{named} {eval} {quote}"))
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::process::Command;

    use super::*;

    #[test]
    fn a_script_survives_the_host_shell_that_types_it() {
        let script = "print('it\\'s \"quoted\"')\nprint($HOME)";

        let zsh = String::try_from(HostQuote {
            host_shell: "/bin/zsh",
            interpreter: "python3",
            script,
        })
        .expect("zsh");
        assert_eq!(
            zsh, "python3 -c $'print(\\'it\\\\\\'s \"quoted\"\\')\\nprint($HOME)'",
            "a POSIX host needs $'' so the newline arrives as an escape, not as Enter"
        );

        let nu = String::try_from(HostQuote {
            host_shell: "/opt/homebrew/bin/nu",
            interpreter: "python3",
            script,
        })
        .expect("nu");
        assert_eq!(
            nu, "python3 -c \"print('it\\\\'s \\\"quoted\\\"')\\nprint($HOME)\"",
            "nushell has no $'' and does not expand $ inside a plain double-quoted string"
        );

        let fish = String::try_from(HostQuote {
            host_shell: "/usr/local/bin/fish",
            interpreter: "python3",
            script,
        })
        .expect("fish");
        assert_eq!(
            fish, "python3 -c 'print(\\'it\\\\\\'s \"quoted\"\\')'\\n'print($HOME)'",
            "fish single quotes suppress $ expansion and splice \\n outside quotes"
        );
        assert!(!fish.contains('\n') && !fish.contains('\r'));

        let fish_crlf = String::try_from(HostQuote {
            host_shell: "fish",
            interpreter: "python3",
            script: "a\r\nb",
        })
        .expect("fish crlf");
        assert_eq!(fish_crlf, "python3 -c 'a'\\r''\\n'b'");
    }

    #[test]
    fn each_interpreter_gets_the_flag_that_makes_it_read_a_script() {
        for (interpreter, expected) in [
            ("bash", "bash -c "),
            ("python3", "python3 -c "),
            ("node", "node -e "),
            ("/usr/local/bin/bun", "/usr/local/bin/bun -e "),
            ("ruby", "ruby -e "),
            ("perl", "perl -e "),
            ("deno", "deno eval "),
            ("php", "php -r "),
            ("/usr/bin/env node", "/usr/bin/env node -e "),
            ("/usr/bin/env -S ruby -w", "/usr/bin/env -S ruby -w -e "),
            ("env bun", "env bun -e "),
            ("env -u HOME perl", "env -u HOME perl -e "),
            ("/usr/bin/env deno", "/usr/bin/env deno eval "),
            ("/usr/bin/env php", "/usr/bin/env php -r "),
            ("/usr/bin/env python3", "/usr/bin/env python3 -c "),
        ] {
            let line = String::try_from(HostQuote {
                host_shell: "/bin/zsh",
                interpreter,
                script: "1",
            })
            .expect(interpreter);
            assert!(
                line.starts_with(expected),
                "{interpreter} reads a script from {expected:?}, got: {line}"
            );
        }
        assert_eq!(
            <&str>::from(&HostQuote {
                host_shell: "",
                interpreter: "env FOO=bar /usr/local/bin/node",
                script: "",
            }),
            "-e"
        );
        assert_eq!(
            <&str>::from(&HostQuote {
                host_shell: "",
                interpreter: "env -i FOO=bar deno",
                script: "",
            }),
            "eval"
        );
    }

    #[test]
    fn an_interpreter_may_carry_flags_but_never_shell_syntax() {
        assert!(
            String::try_from(HostQuote {
                host_shell: "/bin/zsh",
                interpreter: "python3 -u",
                script: "pass",
            })
            .is_ok()
        );
        assert!(
            String::try_from(HostQuote {
                host_shell: "/bin/zsh",
                interpreter: "/usr/bin/env node",
                script: "1",
            })
            .is_ok()
        );
        assert!(
            String::try_from(HostQuote {
                host_shell: "/bin/zsh",
                interpreter: "sh; rm -rf /",
                script: "1",
            })
            .is_err()
        );
        assert!(
            String::try_from(HostQuote {
                host_shell: "/bin/zsh",
                interpreter: "sh $(id)",
                script: "1",
            })
            .is_err()
        );
        assert!(
            String::try_from(HostQuote {
                host_shell: "/bin/zsh",
                interpreter: "  ",
                script: "1",
            })
            .is_err()
        );
    }

    #[test]
    fn posix_sh_quoting_handles_leading_dash_and_trailing_newlines() {
        let dash = String::try_from(HostQuote {
            host_shell: "/bin/sh",
            interpreter: "python3",
            script: "-1\n+2",
        })
        .expect("dash");
        assert!(dash.contains("printf -- '-1\\n+2'"));
        assert!(!dash.contains('\n'));

        let trailing = String::try_from(HostQuote {
            host_shell: "/bin/sh",
            interpreter: "python3",
            script: "print(1)\n\n",
        })
        .expect("trailing");
        assert!(trailing.contains("printf -- 'print(1)\\n\\nx'"));
        assert!(trailing.contains("${_vmux_s%x}"));
        assert!(!trailing.contains('\n'));

        #[cfg(unix)]
        {
            let check = String::try_from(HostQuote {
                host_shell: "/bin/sh",
                interpreter: "sh",
                script: "printf '%s' ok\n",
            })
            .expect("sh");
            let out = Command::new("/bin/sh")
                .arg("-c")
                .arg(&check)
                .output()
                .expect("run /bin/sh");
            assert!(out.status.success());
            assert_eq!(out.stdout, b"ok");
        }
    }
}
