use std::path::{Path, PathBuf};

use crate::platform::{Platform, ProcessPlatform};

pub(crate) struct LoginShellDriver;

impl LoginShellDriver {
    pub(crate) fn isolated(
        home: &Path,
        inherited: impl IntoIterator<Item = (String, String)>,
    ) -> Vec<(String, String)> {
        let keys = std::env::var("VMUX_TEST_ENV_KEYS").ok().as_deref() == Some("1");
        let mut environment = Vec::new();
        let mut original_home = None;
        let mut rustup_home = None;
        for (key, value) in inherited {
            if key == "HOME" {
                original_home = Some(PathBuf::from(value));
                continue;
            }
            if key == "RUSTUP_HOME" {
                rustup_home = Some(value);
                continue;
            }
            if matches!(
                key.as_str(),
                "PATH"
                    | "TMPDIR"
                    | "LANG"
                    | "LC_ALL"
                    | "LC_CTYPE"
                    | "SHELL"
                    | "VMUX_DATA_DIR"
                    | "VMUX_PROFILE"
                    | "VMUX_TEST"
                    | "VMUX_TEST_ENV_KEYS"
            ) || (keys
                && matches!(
                    key.as_str(),
                    "ANTHROPIC_API_KEY" | "OPENAI_API_KEY" | "MISTRAL_API_KEY"
                ))
            {
                environment.push((key, value));
            }
        }
        if let Some(rustup_home) = rustup_home {
            environment.push(("RUSTUP_HOME".into(), rustup_home));
        } else if let Some(original_home) = original_home {
            environment.push((
                "RUSTUP_HOME".into(),
                original_home.join(".rustup").to_string_lossy().into_owned(),
            ));
        }
        environment.push((
            "CARGO_HOME".into(),
            home.join(".cargo").to_string_lossy().into_owned(),
        ));
        environment.push(("HOME".into(), home.to_string_lossy().into_owned()));
        environment.push((
            "VIBE_HOME".into(),
            home.join(".vibe").to_string_lossy().into_owned(),
        ));
        environment.push(("VIBE_TEST_DISABLE_KEYRING".into(), "1".into()));
        environment.push((
            "CODEX_HOME".into(),
            home.join(".codex").to_string_lossy().into_owned(),
        ));
        for key in ["CLAUDE_CONFIG_DIR", "CLAUDE_SECURESTORAGE_CONFIG_DIR"] {
            environment.push((
                key.into(),
                home.join(".claude").to_string_lossy().into_owned(),
            ));
        }
        environment.push((
            "XDG_CONFIG_HOME".into(),
            home.join(".config").to_string_lossy().into_owned(),
        ));
        environment.push((
            "XDG_CACHE_HOME".into(),
            home.join(".cache").to_string_lossy().into_owned(),
        ));
        environment.push((
            "XDG_DATA_HOME".into(),
            home.join(".local/share").to_string_lossy().into_owned(),
        ));
        environment.push((
            "XDG_STATE_HOME".into(),
            home.join(".local/state").to_string_lossy().into_owned(),
        ));
        environment
    }

    pub(crate) fn capture_via_pty(shell: &str, args: &[String]) -> Option<Vec<u8>> {
        Platform::capture_via_pty(shell, args)
    }

    pub(crate) fn nu_config_paths(shell: &str) -> Option<(String, String)> {
        Platform::nu_config_paths(shell)
    }
}
