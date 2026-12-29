use std::fmt::Write;

pub struct HostQuote<'a>(pub &'a str);

impl HostQuote<'_> {
    pub fn hand_to(&self, interpreter: &str, script: &str) -> Result<String, String> {
        let named = interpreter.trim();
        let plain = named
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | '+' | ' '));
        if named.is_empty() || !plain {
            return Err(format!(
                "run.shell is not a plain program name: {interpreter}"
            ));
        }
        let eval = HostQuote(named).eval_flag();
        if self.is_posix_sh() && script.ends_with('\n') {
            return Ok(format!(
                "(_vmux_s={}; {named} {eval} \"${{_vmux_s%x}}\")",
                ScriptText(script).posix_sh_printf_with_sentinel()
            ));
        }
        Ok(format!("{named} {eval} {}", self.quote(script)))
    }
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

    fn base_name(&self) -> String {
        self.0
            .rsplit('/')
            .next()
            .unwrap_or(self.0)
            .trim()
            .to_ascii_lowercase()
    }

    fn is_posix_sh(&self) -> bool {
        matches!(self.base_name().as_str(), "sh" | "dash" | "ash")
    }

    fn quote(&self, text: &str) -> String {
        match self.base_name().as_str() {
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
        let mut out = String::with_capacity(self.0.len() + 19);
        out.push_str("\"$(printf -- '");
        self.write_printf_escaped(&mut out);
        out.push_str("')\"");
        out
    }

    fn posix_sh_printf_with_sentinel(&self) -> String {
        let mut out = String::with_capacity(self.0.len() + 20);
        out.push_str("$(printf -- '");
        self.write_printf_escaped(&mut out);
        out.push_str("x')");
        out
    }

    fn write_printf_escaped(&self, out: &mut String) {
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
    #[cfg(unix)]
    use std::process::Command;

    use super::*;

    #[test]
    fn a_script_survives_the_host_shell_that_types_it() {
        let script = "print('it\\'s \"quoted\"')\nprint($HOME)";

        let zsh = HostQuote("/bin/zsh")
            .hand_to("python3", script)
            .expect("zsh");
        assert_eq!(
            zsh, "python3 -c $'print(\\'it\\\\\\'s \"quoted\"\\')\\nprint($HOME)'",
            "a POSIX host needs $'' so the newline arrives as an escape, not as Enter"
        );

        let nu = HostQuote("/opt/homebrew/bin/nu")
            .hand_to("python3", script)
            .expect("nu");
        assert_eq!(
            nu, "python3 -c \"print('it\\\\'s \\\"quoted\\\"')\\nprint($HOME)\"",
            "nushell has no $'' and does not expand $ inside a plain double-quoted string"
        );

        let fish = HostQuote("/usr/local/bin/fish")
            .hand_to("python3", script)
            .expect("fish");
        assert_eq!(
            fish, "python3 -c 'print(\\'it\\\\\\'s \"quoted\"\\')'\\n'print($HOME)'",
            "fish single quotes suppress $ expansion and splice \\n outside quotes"
        );
        assert!(!fish.contains('\n') && !fish.contains('\r'));

        let fish_crlf = HostQuote("fish")
            .hand_to("python3", "a\r\nb")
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
            let line = HostQuote("/bin/zsh")
                .hand_to(interpreter, "1")
                .expect(interpreter);
            assert!(
                line.starts_with(expected),
                "{interpreter} reads a script from {expected:?}, got: {line}"
            );
        }
        assert_eq!(
            HostQuote("env FOO=bar /usr/local/bin/node").eval_flag(),
            "-e"
        );
        assert_eq!(HostQuote("env -i FOO=bar deno").eval_flag(), "eval");
    }

    #[test]
    fn an_interpreter_may_carry_flags_but_never_shell_syntax() {
        assert!(HostQuote("/bin/zsh").hand_to("python3 -u", "pass").is_ok());
        assert!(
            HostQuote("/bin/zsh")
                .hand_to("/usr/bin/env node", "1")
                .is_ok()
        );
        assert!(HostQuote("/bin/zsh").hand_to("sh; rm -rf /", "1").is_err());
        assert!(HostQuote("/bin/zsh").hand_to("sh $(id)", "1").is_err());
        assert!(HostQuote("/bin/zsh").hand_to("  ", "1").is_err());
    }

    #[test]
    fn posix_sh_quoting_handles_leading_dash_and_trailing_newlines() {
        let dash = HostQuote("/bin/sh")
            .hand_to("python3", "-1\n+2")
            .expect("dash");
        assert!(dash.contains("printf -- '-1\\n+2'"));
        assert!(!dash.contains('\n'));

        let trailing = HostQuote("/bin/sh")
            .hand_to("python3", "print(1)\n\n")
            .expect("trailing");
        assert!(trailing.contains("printf -- 'print(1)\\n\\nx'"));
        assert!(trailing.contains("${_vmux_s%x}"));
        assert!(!trailing.contains('\n'));

        #[cfg(unix)]
        {
            let check = HostQuote("/bin/sh")
                .hand_to("sh", "printf '%s' ok\n")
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
