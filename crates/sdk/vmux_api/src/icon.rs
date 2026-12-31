pub use vmux_ecs::channel::wire::icon::{BuiltinIcon, PageIcon};

pub struct ShellIcon<'a>(pub &'a str);

impl TryFrom<ShellIcon<'_>> for BuiltinIcon {
    type Error = ();

    fn try_from(shell: ShellIcon<'_>) -> Result<Self, Self::Error> {
        let lower = shell
            .0
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(shell.0)
            .to_ascii_lowercase();
        match lower.trim_end_matches(".exe") {
            "nu" | "nushell" => Ok(BuiltinIcon::Nushell),
            "bash" | "sh" => Ok(BuiltinIcon::Bash),
            "zsh" => Ok(BuiltinIcon::Zsh),
            _ => Err(()),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct StoredPageIcons<'a>(pub &'a str);

impl From<StoredPageIcons<'_>> for Option<(String, Vec<String>)> {
    fn from(input: StoredPageIcons<'_>) -> Self {
        let mut normalized = String::with_capacity(input.0.len());
        let mut unknown = Vec::new();
        for line in input.0.split_inclusive('\n') {
            let (content, newline) = match line.strip_suffix('\n') {
                Some(content) => (content, "\n"),
                None => (line, ""),
            };
            let trimmed = content.trim();
            let name = trimmed
                .strip_prefix("icon: Builtin(")
                .and_then(|value| value.strip_suffix("),"));
            let Some(name) = name else {
                normalized.push_str(line);
                continue;
            };
            if serde_json::from_value::<BuiltinIcon>(serde_json::Value::String(name.to_string()))
                .is_ok()
            {
                normalized.push_str(line);
                continue;
            }
            let indent = content
                .get(..content.len() - content.trim_start().len())
                .unwrap_or_default();
            normalized.push_str(indent);
            normalized.push_str("icon: r#None,");
            normalized.push_str(newline);
            unknown.push(name.to_string());
        }
        if unknown.is_empty() {
            None
        } else {
            Some((normalized, unknown))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_icon_maps_known_shells() {
        assert_eq!(
            BuiltinIcon::try_from(ShellIcon("/opt/homebrew/bin/nu")).ok(),
            Some(BuiltinIcon::Nushell)
        );
        assert_eq!(
            BuiltinIcon::try_from(ShellIcon("/bin/bash")).ok(),
            Some(BuiltinIcon::Bash)
        );
        assert_eq!(
            BuiltinIcon::try_from(ShellIcon("/bin/zsh")).ok(),
            Some(BuiltinIcon::Zsh)
        );
        assert_eq!(
            BuiltinIcon::try_from(ShellIcon("nu")).ok(),
            Some(BuiltinIcon::Nushell)
        );
        assert_eq!(BuiltinIcon::try_from(ShellIcon("/usr/bin/fish")).ok(), None);
    }

    #[test]
    fn favicon_conversion_collapses_empty_to_none() {
        assert_eq!(PageIcon::from(""), PageIcon::None);
        assert_eq!(
            PageIcon::from("https://x/fav.ico"),
            PageIcon::Favicon("https://x/fav.ico".to_string())
        );
    }

    #[test]
    fn accessors() {
        assert_eq!(PageIcon::Favicon("u".into()).as_ref(), "u");
        assert_eq!(PageIcon::Builtin(BuiltinIcon::Users).as_ref(), "");
        assert_eq!(PageIcon::default(), PageIcon::None);
    }

    #[test]
    fn persisted_tool_and_vault_icons_deserialize() {
        for (json, expected) in [
            (r#"{"Builtin":"Hammer"}"#, BuiltinIcon::Hammer),
            (r#"{"Builtin":"Vault"}"#, BuiltinIcon::Vault),
        ] {
            assert_eq!(
                serde_json::from_str::<PageIcon>(json).unwrap(),
                PageIcon::Builtin(expected)
            );
        }
    }

    #[test]
    fn persisted_git_page_icon_remains_loadable() {
        assert_eq!(
            serde_json::from_str::<PageIcon>(r#"{"Builtin":"GitBranch"}"#).unwrap(),
            PageIcon::Builtin(BuiltinIcon::GitBranch)
        );
    }
}
