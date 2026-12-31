use std::env::{self, consts};
use std::path::{Path, PathBuf};

use vmux_contract::agent::McpServerConfig;
use vmux_ecs::ProcessId;
use vmux_path::Executable;
use vmux_profile::Profile;

pub(crate) struct McpLaunchSpec {
    cwd: PathBuf,
    builtin: Option<BuiltinMcpSpec>,
    #[cfg(test)]
    sidecar: Option<PathBuf>,
    #[cfg(test)]
    profile: Option<String>,
}

struct BuiltinMcpSpec {
    anchor: ProcessId,
    run_timeout_secs: u64,
    shell: String,
}

impl McpLaunchSpec {
    const LONG_RUN_TIMEOUT_SECS: u64 = 600;
}

impl From<&Path> for McpLaunchSpec {
    fn from(cwd: &Path) -> Self {
        Self {
            cwd: cwd.to_path_buf(),
            builtin: None,
            #[cfg(test)]
            sidecar: None,
            #[cfg(test)]
            profile: None,
        }
    }
}

impl From<(&Path, ProcessId, &str)> for McpLaunchSpec {
    fn from((cwd, anchor, shell): (&Path, ProcessId, &str)) -> Self {
        Self {
            cwd: cwd.to_path_buf(),
            builtin: Some(BuiltinMcpSpec {
                anchor,
                run_timeout_secs: Self::LONG_RUN_TIMEOUT_SECS,
                shell: shell.to_string(),
            }),
            #[cfg(test)]
            sidecar: None,
            #[cfg(test)]
            profile: None,
        }
    }
}

pub(super) struct SidecarDir(pub(super) Option<PathBuf>);

impl From<()> for SidecarDir {
    fn from((): ()) -> Self {
        let Some(current) = env::current_exe().ok() else {
            return Self(None);
        };
        let Some(dir) = current.parent() else {
            return Self(None);
        };
        let sidecar = dir.join(format!("vmux{}", consts::EXE_SUFFIX));
        if Executable::at(&sidecar).is_none() {
            return Self(None);
        }
        Self(sidecar.parent().map(Path::to_path_buf))
    }
}

#[cfg(test)]
impl McpLaunchSpec {
    fn resolve_with_sidecar(
        mut self,
        sidecar: &Path,
        profile: &str,
    ) -> Result<McpServerConfig, String> {
        self.sidecar = Some(sidecar.to_path_buf());
        self.profile = Some(profile.to_string());
        McpServerConfig::try_from(self)
    }

    fn args(self, profile: &str) -> Vec<String> {
        let sidecar = env::current_exe().unwrap();
        self.resolve_with_sidecar(&sidecar, profile).unwrap().args
    }
}

impl TryFrom<McpLaunchSpec> for McpServerConfig {
    type Error = String;

    fn try_from(spec: McpLaunchSpec) -> Result<Self, Self::Error> {
        #[cfg(test)]
        let sidecar = match spec.sidecar {
            Some(sidecar) => sidecar,
            None => {
                let current = env::current_exe()
                    .map_err(|error| format!("resolve current executable failed: {error}"))?;
                let Some(dir) = current.parent() else {
                    return Err("current executable has no parent directory".to_string());
                };
                dir.join(format!("vmux{}", consts::EXE_SUFFIX))
            }
        };
        #[cfg(not(test))]
        let sidecar = {
            let current = env::current_exe()
                .map_err(|error| format!("resolve current executable failed: {error}"))?;
            let Some(dir) = current.parent() else {
                return Err("current executable has no parent directory".to_string());
            };
            dir.join(format!("vmux{}", consts::EXE_SUFFIX))
        };
        #[cfg(test)]
        let profile = spec
            .profile
            .unwrap_or_else(|| Profile::current().id().to_string());
        #[cfg(not(test))]
        let profile = Profile::current().id().to_string();
        let launch_args = match &spec.builtin {
            None => vec!["--profile".to_string(), profile],
            Some(builtin) => {
                let mut args = vec![
                    "mcp".to_string(),
                    "--anchor".to_string(),
                    builtin.anchor.to_string(),
                    "--profile".to_string(),
                    profile,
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
        };
        if Executable::at(&sidecar).is_some() {
            return Ok(Self {
                command: sidecar.to_string_lossy().to_string(),
                args: launch_args,
                cwd: None,
            });
        }
        let mut workspace = None;
        let mut current = spec.cwd.as_path();
        loop {
            if current.join("Cargo.toml").is_file() {
                workspace = Some(current.to_path_buf());
                break;
            }
            let Some(parent) = current.parent() else {
                break;
            };
            current = parent;
        }
        let workspace =
            workspace.ok_or_else(|| format!("vmux executable not found: {}", sidecar.display()))?;
        let mut args: Vec<String> = ["run", "--quiet", "-p", "vmux_cli", "--bin", "vmux", "--"]
            .into_iter()
            .map(str::to_string)
            .collect();
        args.extend(launch_args);
        Ok(Self {
            command: "cargo".to_string(),
            args,
            cwd: Some(workspace),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process;

    use super::*;

    #[test]
    fn proxy_args_omit_builtin_mcp_subcommand_and_keep_profile() {
        for profile in ["personal", "gregor"] {
            let args = McpLaunchSpec::from(Path::new("/workspace")).args(profile);
            assert_eq!(args, vec!["--profile", profile]);
            assert!(!args.iter().any(|arg| arg == "mcp"));
        }
    }

    #[test]
    fn mcp_args_always_append_profile() {
        let anchor = ProcessId::default();
        for profile in ["personal", "gregor"] {
            let args = McpLaunchSpec::from((Path::new("/workspace"), anchor, "nu")).args(profile);
            assert!(
                args.windows(2)
                    .any(|w| w[0] == "--profile" && w[1] == profile)
            );
        }
    }

    #[test]
    fn acp_args_append_acp_terminals_flag() {
        let anchor = ProcessId::default();
        let acp = McpLaunchSpec::from((Path::new("/workspace"), anchor, "")).args("personal");
        assert!(acp.iter().any(|a| a == "--acp-session"));
        assert!(acp.iter().any(|a| a == "--acp-terminals"));
    }

    #[test]
    fn falls_back_to_cargo_run_when_sidecar_is_missing() {
        let temp = env::temp_dir().join(format!("vmux-agent-mcp-{}", process::id()));
        let workspace = temp.join("workspace");
        fs::create_dir_all(&workspace).unwrap();
        fs::write(workspace.join("Cargo.toml"), b"[workspace]\n").unwrap();

        let config = McpLaunchSpec::from(workspace.as_path())
            .resolve_with_sidecar(&temp.join("missing-vmux"), "personal")
            .unwrap();
        let _ = fs::remove_dir_all(&temp);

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
        let temp = env::temp_dir().join(format!("vmux-anchor-{}", process::id()));
        let workspace = temp.join("workspace");
        fs::create_dir_all(&workspace).unwrap();
        fs::write(workspace.join("Cargo.toml"), b"[workspace]\n").unwrap();

        let anchor = ProcessId::default();
        let config = McpLaunchSpec::from((workspace.as_path(), anchor, "/bin/zsh"))
            .resolve_with_sidecar(&temp.join("missing-vmux"), "personal")
            .unwrap();
        let _ = fs::remove_dir_all(&temp);

        assert!(config.args.windows(2).any(|w| w[0] == "--anchor"));
        assert!(config.args.iter().any(|a| a == &anchor.to_string()));
    }
}
