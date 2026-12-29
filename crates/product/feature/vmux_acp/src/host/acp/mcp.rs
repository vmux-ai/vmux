use std::path::{Path, PathBuf};

use vmux_contract::agent::McpServerConfig;
use vmux_ecs::ProcessId;

pub(crate) struct McpLaunchSpec {
    cwd: PathBuf,
    builtin: Option<BuiltinMcpSpec>,
}

struct BuiltinMcpSpec {
    anchor: ProcessId,
    run_timeout_secs: u64,
    shell: String,
}

impl McpLaunchSpec {
    const LONG_RUN_TIMEOUT_SECS: u64 = 600;

    pub fn proxy(cwd: &Path) -> Self {
        Self {
            cwd: cwd.to_path_buf(),
            builtin: None,
        }
    }

    pub fn acp(cwd: &Path, anchor: ProcessId, shell: &str) -> Self {
        Self {
            cwd: cwd.to_path_buf(),
            builtin: Some(BuiltinMcpSpec {
                anchor,
                run_timeout_secs: Self::LONG_RUN_TIMEOUT_SECS,
                shell: shell.to_string(),
            }),
        }
    }

    pub fn sidecar_dir() -> Option<PathBuf> {
        let sidecar = Self::sidecar_path().ok()?;
        vmux_path::Executable::at(&sidecar)?;
        sidecar.parent().map(Path::to_path_buf)
    }

    pub fn resolve(self) -> Result<McpServerConfig, String> {
        let sidecar = Self::sidecar_path()?;
        let profile = vmux_profile::Profile::current();
        self.resolve_with_sidecar(&sidecar, profile.id())
    }

    fn resolve_with_sidecar(
        self,
        sidecar: &Path,
        profile: &str,
    ) -> Result<McpServerConfig, String> {
        if vmux_path::Executable::at(sidecar).is_some() {
            return Ok(McpServerConfig {
                command: sidecar.to_string_lossy().to_string(),
                args: self.args(profile),
                cwd: None,
            });
        }
        let workspace = self
            .workspace_dir()
            .ok_or_else(|| format!("vmux executable not found: {}", sidecar.display()))?;
        let mut args: Vec<String> = ["run", "--quiet", "-p", "vmux_cli", "--bin", "vmux", "--"]
            .into_iter()
            .map(str::to_string)
            .collect();
        args.extend(self.args(profile));
        Ok(McpServerConfig {
            command: "cargo".to_string(),
            args,
            cwd: Some(workspace),
        })
    }

    fn args(&self, profile: &str) -> Vec<String> {
        let Some(builtin) = &self.builtin else {
            return vec!["--profile".to_string(), profile.to_string()];
        };
        let mut args = vec![
            "mcp".to_string(),
            "--anchor".to_string(),
            builtin.anchor.to_string(),
            "--profile".to_string(),
            profile.to_string(),
            "--run-timeout-secs".to_string(),
            builtin.run_timeout_secs.to_string(),
        ];
        if !builtin.shell.trim().is_empty() {
            args.push("--shell".to_string());
            args.push(builtin.shell.clone());
        }
        args.push("--acp-session".to_string());
        args.push("--acp-terminals".to_string());
        args
    }

    fn workspace_dir(&self) -> Option<PathBuf> {
        let mut current = self.cwd.as_path();
        loop {
            if current.join("Cargo.toml").is_file() {
                return Some(current.to_path_buf());
            }
            current = current.parent()?;
        }
    }

    fn sidecar_path() -> Result<PathBuf, String> {
        let current = std::env::current_exe()
            .map_err(|error| format!("resolve current executable failed: {error}"))?;
        let Some(dir) = current.parent() else {
            return Err("current executable has no parent directory".to_string());
        };
        Ok(dir.join(format!("vmux{}", std::env::consts::EXE_SUFFIX)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_args_omit_builtin_mcp_subcommand_and_keep_profile() {
        for profile in ["personal", "gregor"] {
            let args = McpLaunchSpec::proxy(Path::new("/workspace")).args(profile);
            assert_eq!(args, vec!["--profile", profile]);
            assert!(!args.iter().any(|arg| arg == "mcp"));
        }
    }

    #[test]
    fn mcp_args_always_append_profile() {
        let anchor = ProcessId::default();
        for profile in ["personal", "gregor"] {
            let args = McpLaunchSpec::acp(Path::new("/workspace"), anchor, "nu").args(profile);
            assert!(
                args.windows(2)
                    .any(|w| w[0] == "--profile" && w[1] == profile)
            );
        }
    }

    #[test]
    fn acp_args_append_acp_terminals_flag() {
        let anchor = ProcessId::default();
        let acp = McpLaunchSpec::acp(Path::new("/workspace"), anchor, "").args("personal");
        assert!(acp.iter().any(|a| a == "--acp-session"));
        assert!(acp.iter().any(|a| a == "--acp-terminals"));
    }

    #[test]
    fn falls_back_to_cargo_run_when_sidecar_is_missing() {
        let temp = std::env::temp_dir().join(format!("vmux-agent-mcp-{}", std::process::id()));
        let workspace = temp.join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        std::fs::write(workspace.join("Cargo.toml"), b"[workspace]\n").unwrap();

        let config = McpLaunchSpec::proxy(&workspace)
            .resolve_with_sidecar(&temp.join("missing-vmux"), "personal")
            .unwrap();
        let _ = std::fs::remove_dir_all(&temp);

        assert_eq!(config.command, "cargo");
        assert_eq!(
            config.args,
            vec![
                "run",
                "--quiet",
                "-p",
                "vmux_cli",
                "--bin",
                "vmux",
                "--",
                "--profile",
                "personal",
            ]
        );
        assert_eq!(config.cwd, Some(workspace));
    }

    #[test]
    fn explicit_builtin_mcp_resolve_appends_anchor_to_args() {
        let temp = std::env::temp_dir().join(format!("vmux-anchor-{}", std::process::id()));
        let workspace = temp.join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        std::fs::write(workspace.join("Cargo.toml"), b"[workspace]\n").unwrap();

        let anchor = ProcessId::default();
        let config = McpLaunchSpec::acp(&workspace, anchor, "/bin/zsh")
            .resolve_with_sidecar(&temp.join("missing-vmux"), "personal")
            .unwrap();
        let _ = std::fs::remove_dir_all(&temp);

        assert!(config.args.windows(2).any(|w| w[0] == "--anchor"));
        assert!(config.args.iter().any(|a| a == &anchor.to_string()));
    }
}
