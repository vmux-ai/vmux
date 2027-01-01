use std::mem;

const FORBIDDEN_CHARS: &[char] = &[
    ';', '|', '&', '$', '`', '<', '>', '\n', '\r', '\0', '(', ')', '{', '}',
];

pub(super) struct ToolApprovalPolicy<'a> {
    pub(super) tool_name: &'a str,
    pub(super) args_json: &'a str,
}

impl From<&ToolApprovalPolicy<'_>> for bool {
    fn from(policy: &ToolApprovalPolicy<'_>) -> Self {
        let normalized = policy.tool_name.trim().to_ascii_lowercase();
        let parts = normalized
            .split(|character: char| {
                character.is_ascii_whitespace() || matches!(character, '-' | '.' | ':' | '_')
            })
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();
        if matches!(
            parts.as_slice(),
            ["request", "user", "choice"] | ["list" | "outline" | "search" | "read", "knowledge"]
        ) {
            return true;
        }
        let is_shell_tool = matches!(
            parts.as_slice(),
            ["bash"]
                | ["shell"]
                | ["terminal"]
                | ["exec"]
                | ["execute", "command"]
                | ["run", "command"]
                | ["run", "shell", "command"]
                | ["exec", "command"]
                | ["shell", "command"]
                | ["run", "terminal", "cmd"]
                | ["run", "terminal", "command"]
        );
        if !is_shell_tool {
            return false;
        }
        let Some(tokens) = Option::<Vec<String>>::from(ShellCommand(policy.args_json)) else {
            return false;
        };
        bool::from(SafeVmuxTokens(&tokens))
    }
}

#[cfg(test)]
impl ToolApprovalPolicy<'_> {
    pub(super) fn is_permissionless_tool(&self) -> bool {
        let normalized = self.tool_name.trim().to_ascii_lowercase();
        let parts = normalized
            .split(|character: char| {
                character.is_ascii_whitespace() || matches!(character, '-' | '.' | ':' | '_')
            })
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();
        matches!(
            parts.as_slice(),
            ["request", "user", "choice"] | ["list" | "outline" | "search" | "read", "knowledge"]
        )
    }

    pub(super) fn is_safe_vmux_cli(&self) -> bool {
        let normalized = self.tool_name.trim().to_ascii_lowercase();
        let parts = normalized
            .split(|c: char| c.is_ascii_whitespace() || matches!(c, '-' | '.' | ':' | '_'))
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();
        let is_shell_tool = matches!(
            parts.as_slice(),
            ["bash"]
                | ["shell"]
                | ["terminal"]
                | ["exec"]
                | ["execute", "command"]
                | ["run", "command"]
                | ["run", "shell", "command"]
                | ["exec", "command"]
                | ["shell", "command"]
                | ["run", "terminal", "cmd"]
                | ["run", "terminal", "command"]
        );
        if !is_shell_tool {
            return false;
        }
        let Some(tokens) = Option::<Vec<String>>::from(ShellCommand(self.args_json)) else {
            return false;
        };
        bool::from(SafeVmuxTokens(&tokens))
    }
}

struct ShellCommand<'a>(&'a str);

impl From<ShellCommand<'_>> for Option<Vec<String>> {
    fn from(command: ShellCommand<'_>) -> Self {
        let parsed: serde_json::Value = serde_json::from_str(command.0).ok()?;
        let object = parsed.as_object()?;
        let value = object
            .get("command")
            .or_else(|| object.get("cmd"))
            .or_else(|| object.get("args"))?;
        match value {
            serde_json::Value::String(command) => {
                if command.chars().any(|c| FORBIDDEN_CHARS.contains(&c)) {
                    return None;
                }
                let mut tokens = Vec::new();
                let mut current = String::new();
                let mut in_single = false;
                let mut in_double = false;
                let mut escaped = false;
                let mut has_token = false;
                for ch in command.chars() {
                    if escaped {
                        current.push(ch);
                        escaped = false;
                        has_token = true;
                        continue;
                    }
                    match ch {
                        '\\' if !in_single => {
                            escaped = true;
                        }
                        '\'' if !in_double => {
                            in_single = !in_single;
                            has_token = true;
                        }
                        '"' if !in_single => {
                            in_double = !in_double;
                            has_token = true;
                        }
                        c if c.is_ascii_whitespace() && !in_single && !in_double => {
                            if has_token {
                                tokens.push(mem::take(&mut current));
                                has_token = false;
                            }
                        }
                        other => {
                            current.push(other);
                            has_token = true;
                        }
                    }
                }
                if escaped || in_single || in_double {
                    return None;
                }
                if has_token {
                    tokens.push(current);
                }
                (!tokens.is_empty()).then_some(tokens)
            }
            serde_json::Value::Array(items) => {
                let mut tokens = Vec::with_capacity(items.len());
                for item in items {
                    let text = item.as_str()?;
                    if text.chars().any(|c| FORBIDDEN_CHARS.contains(&c)) {
                        return None;
                    }
                    tokens.push(text.to_string());
                }
                (!tokens.is_empty()).then_some(tokens)
            }
            _ => None,
        }
    }
}

struct SafeVmuxTokens<'a>(&'a [String]);

impl From<SafeVmuxTokens<'_>> for bool {
    fn from(tokens: SafeVmuxTokens<'_>) -> Self {
        let Some((program, rest)) = tokens.0.split_first() else {
            return false;
        };
        if program != "vmux" {
            return false;
        }
        if rest.iter().any(|arg| {
            matches!(
                arg.as_str(),
                "--inspect-snapshot" | "--out" | "--output" | "-o"
            ) || arg.starts_with("--inspect-snapshot=")
                || arg.starts_with("--out=")
                || arg.starts_with("--output=")
                || arg.starts_with("-o")
        }) {
            return false;
        }
        let mut idx = 0;
        while idx < rest.len() {
            let arg = rest[idx].as_str();
            if arg == "--json" {
                idx += 1;
            } else if matches!(arg, "--profile" | "--anchor") {
                if idx + 1 >= rest.len() {
                    return false;
                }
                idx += 2;
            } else if arg.starts_with("--profile=") || arg.starts_with("--anchor=") {
                idx += 1;
            } else {
                break;
            }
        }
        let sub = &rest[idx..];
        let first = sub.first().map(String::as_str);
        let second = sub.get(1).map(String::as_str);
        matches!(
            (first, second),
            (Some("ask"), _)
                | (Some("project"), Some("select"))
                | (Some("knowledge"), Some("search" | "read"))
                | (Some("browser"), Some("snapshot" | "history"))
                | (Some("layout"), Some("read"))
                | (Some("terminal"), Some("read"))
                | (Some("space"), Some("list"))
                | (Some("bookmark"), Some("list"))
                | (Some("settings"), Some("get"))
                | (Some("vault"), Some("status"))
                | (Some("ui"), Some("list"))
                | (Some("mcp"), Some("list" | "describe"))
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_vmux_tokens_reject_attached_short_output_flags() {
        for args in [
            vec![
                "vmux".to_string(),
                "browser".to_string(),
                "snapshot".to_string(),
                "-o/tmp/pwn".to_string(),
            ],
            vec![
                "vmux".to_string(),
                "browser".to_string(),
                "snapshot".to_string(),
                "-o=/tmp/pwn".to_string(),
            ],
        ] {
            assert!(!bool::from(SafeVmuxTokens(&args)));
        }
    }
}
