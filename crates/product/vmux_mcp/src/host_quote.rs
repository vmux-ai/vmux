use std::fmt::Write;

pub struct HostQuote;

impl HostQuote {
    pub fn handing_to(host_shell: &str, interpreter: &str, script: &str) -> Result<String, String> {
        let named = interpreter.trim();
        let plain = named
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | '+' | ' '));
        if named.is_empty() || !plain {
            return Err(format!(
                "run.shell is not a plain program name: {interpreter}"
            ));
        }
        let eval = HostShellQuote(named).eval_flag();
        Ok(format!(
            "{named} {eval} {}",
            HostShellQuote(host_shell).quote(script)
        ))
    }
}

struct HostShellQuote<'a>(&'a str);

impl HostShellQuote<'_> {
    fn eval_flag(&self) -> &'static str {
        let mut tokens = self.0.split_whitespace();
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
                if token.starts_with('-') {
                    continue;
                }
                if token.contains('=') && !token.starts_with('=') {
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

    fn quote(&self, text: &str) -> String {
        let base = self
            .0
            .rsplit('/')
            .next()
            .unwrap_or(self.0)
            .trim()
            .to_ascii_lowercase();
        match base.as_str() {
            "nu" | "nushell" => ScriptText(text).double_quoted(),
            "fish" => ScriptText(text).fish_quoted(),
            "sh" | "dash" | "ash" => ScriptText(text).posix_sh_quoted(),
            _ => ScriptText(text).ansi_c_quoted(),
        }
    }
}

struct ScriptText<'a>(&'a str);

impl ScriptText<'_> {
    fn double_quoted(&self) -> String {
        let mut out = String::with_capacity(self.0.len() + 2);
        out.push('"');
        for c in self.0.chars() {
            match c {
                '\\' => out.push_str("\\\\"),
                '"' => out.push_str("\\\""),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if c.is_ascii_control() => {
                    let _ = write!(out, "\\u{{{:x}}}", c as u32);
                }
                _ => out.push(c),
            }
        }
        out.push('"');
        out
    }

    fn fish_quoted(&self) -> String {
        let mut out = String::with_capacity(self.0.len() + 2);
        out.push('\'');
        for c in self.0.chars() {
            match c {
                '\\' => out.push_str("\\\\"),
                '\'' => out.push_str("\\'"),
                '\n' => out.push_str("'\\n'"),
                '\r' => out.push_str("'\\r'"),
                '\t' => out.push_str("'\\t'"),
                c if c.is_ascii_control() => {
                    let _ = write!(out, "'\\x{:02x}'", c as u32);
                }
                _ => out.push(c),
            }
        }
        out.push('\'');
        out
    }

    fn posix_sh_quoted(&self) -> String {
        if !self.0.chars().any(|c| c.is_ascii_control()) {
            let mut out = String::with_capacity(self.0.len() + 2);
            out.push('\'');
            for c in self.0.chars() {
                if c == '\'' {
                    out.push_str("'\\''");
                } else {
                    out.push(c);
                }
            }
            out.push('\'');
            return out;
        }
        let mut out = String::with_capacity(self.0.len() + 16);
        out.push_str("\"$(printf '");
        for c in self.0.chars() {
            match c {
                '\'' => out.push_str("'\\''"),
                '\\' => out.push_str("\\\\"),
                '%' => out.push_str("%%"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if c.is_ascii_control() => {
                    let _ = write!(out, "\\{:03o}", c as u32);
                }
                _ => out.push(c),
            }
        }
        out.push_str("')\"");
        out
    }

    fn ansi_c_quoted(&self) -> String {
        let mut out = String::with_capacity(self.0.len() + 3);
        out.push_str("$'");
        for c in self.0.chars() {
            match c {
                '\\' => out.push_str("\\\\"),
                '\'' => out.push_str("\\'"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if c.is_ascii_control() => {
                    let _ = write!(out, "\\x{:02x}", c as u32);
                }
                _ => out.push(c),
            }
        }
        out.push('\'');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_survives_the_host_shell_that_types_it() {
        let script = "print('it\\'s \"quoted\"')\nprint($HOME)";

        let zsh = HostQuote::handing_to("/bin/zsh", "python3", script).expect("zsh");
        assert_eq!(
            zsh, "python3 -c $'print(\\'it\\\\\\'s \"quoted\"\\')\\nprint($HOME)'",
            "a POSIX host needs $'' so the newline arrives as an escape, not as Enter"
        );

        let nu = HostQuote::handing_to("/opt/homebrew/bin/nu", "python3", script).expect("nu");
        assert_eq!(
            nu, "python3 -c \"print('it\\\\'s \\\"quoted\\\"')\\nprint($HOME)\"",
            "nushell has no $'' and does not expand $ inside a plain double-quoted string"
        );

        let fish = HostQuote::handing_to("/usr/local/bin/fish", "python3", script).expect("fish");
        assert_eq!(
            fish, "python3 -c 'print(\\'it\\\\\\'s \"quoted\"\\')'\\n'print($HOME)'",
            "fish single quotes suppress $ expansion and splice \\n outside quotes"
        );
        assert!(!fish.contains('\n') && !fish.contains('\r'));

        let fish_crlf = HostQuote::handing_to("fish", "python3", "a\r\nb").expect("fish crlf");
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
            let line = HostQuote::handing_to("/bin/zsh", interpreter, "1").expect(interpreter);
            assert!(
                line.starts_with(expected),
                "{interpreter} reads a script from {expected:?}, got: {line}"
            );
        }
        assert_eq!(
            HostShellQuote("env FOO=bar /usr/local/bin/node").eval_flag(),
            "-e"
        );
        assert_eq!(HostShellQuote("env -i FOO=bar deno").eval_flag(), "eval");
    }

    #[test]
    fn an_interpreter_may_carry_flags_but_never_shell_syntax() {
        assert!(HostQuote::handing_to("/bin/zsh", "python3 -u", "pass").is_ok());
        assert!(HostQuote::handing_to("/bin/zsh", "/usr/bin/env node", "1").is_ok());
        assert!(HostQuote::handing_to("/bin/zsh", "sh; rm -rf /", "1").is_err());
        assert!(HostQuote::handing_to("/bin/zsh", "sh $(id)", "1").is_err());
        assert!(HostQuote::handing_to("/bin/zsh", "  ", "1").is_err());
    }
}
