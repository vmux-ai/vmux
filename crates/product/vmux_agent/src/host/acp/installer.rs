use std::ffi::OsString;
use std::path::Path;

use vmux_api::protocol::{AcpSpawnWithMcp, ClientMessage, ManagedMcpServer};
use vmux_contract::agent::McpServerConfig;
use vmux_contract::event::InstallPhase;
use vmux_contract::session::{AgentId, SessionId};
use vmux_ecs::{Cwd, ProcessAnchor};
use vmux_os::installer::archive::ArchiveKind;
use vmux_os::installer::package_path::PackagePath;

use super::environment::AcpEnvConfig;
use super::mcp::{McpLaunchSpec, SidecarDir};
use super::registry::{BinaryTarget, PackageDist};
use super::{AcpInstallKey, AcpLaunch, InstallState, PendingAcpInstall};
use crate::AcpSessionId;
use crate::platform::PathSeparator;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ResolvedAgent {
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub path_prepend: Option<String>,
    pub package_added: bool,
}

impl From<&PendingAcpInstall> for AcpInstallKey {
    fn from(request: &PendingAcpInstall) -> Self {
        let fallback = request.fallback.as_ref();
        Self {
            profile: request.profile,
            agents: request.agents.clone(),
            catalog: request.catalog,
            catalog_revision: request.catalog_revision,
            agent_id: request.agent_id.clone(),
            version: fallback.and_then(|config| config.version.clone()),
            fallback_command: fallback
                .map(|config| config.command.clone())
                .unwrap_or_default(),
            fallback_args: fallback
                .map(|config| config.args.clone())
                .unwrap_or_default(),
            fallback_env: fallback
                .map(|config| config.env.clone())
                .unwrap_or_default(),
            shell: request.shell.clone(),
        }
    }
}

pub(super) struct SpawnMessage<'a> {
    pub(super) launch: &'a AcpLaunch,
    pub(super) default_shell: Option<String>,
    pub(super) env_config: AcpEnvConfig,
    pub(super) session_id: &'a SessionId,
    pub(super) agent_id: &'a AgentId,
    pub(super) cwd: &'a Cwd,
    pub(super) anchor: &'a ProcessAnchor,
    pub(super) resume: Option<&'a AcpSessionId>,
    pub(super) managed_mcp_servers: Vec<ManagedMcpServer>,
}

impl From<SpawnMessage<'_>> for ClientMessage {
    fn from(message: SpawnMessage<'_>) -> Self {
        let spec = if message.env_config.builtin_mcp {
            let shell = message
                .default_shell
                .as_deref()
                .or(message.env_config.shell.as_deref())
                .unwrap_or_default();
            McpLaunchSpec::from((message.cwd.0.as_path(), message.anchor.0, shell))
        } else {
            McpLaunchSpec::from(message.cwd.0.as_path())
        };
        let mcp = McpServerConfig::try_from(spec)
            .inspect_err(|e| tracing::warn!("acp: vmux sidecar unresolved: {e}"))
            .ok();
        let profile = vmux_profile::Profile::from(()).id;
        let mut env = message.launch.env.clone();
        env.retain(|(key, _)| key != "VMUX_ANCHOR" && key != "VMUX_PROFILE");
        env.push(("VMUX_ANCHOR".to_string(), message.anchor.0.to_string()));
        env.push(("VMUX_PROFILE".to_string(), profile));
        if let Some(dir) = SidecarDir::from(()).0 {
            let sep = PathSeparator::from(()).0;
            let dir_text = dir.to_string_lossy().into_owned();
            let existing = env
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case("PATH"))
                .map(|(_, value)| value.clone())
                .or_else(|| {
                    Option::<OsString>::from(vmux_path::SystemPathEnv)
                        .map(|value| value.to_string_lossy().into_owned())
                })
                .unwrap_or_default();
            let already_first = existing
                .split(sep)
                .next()
                .is_some_and(|first| first == dir_text);
            if !already_first {
                let updated = if existing.is_empty() {
                    dir_text
                } else {
                    format!("{dir_text}{sep}{existing}")
                };
                env.retain(|(key, _)| !key.eq_ignore_ascii_case("PATH"));
                env.push(("PATH".to_string(), updated));
            }
        }
        if !env.iter().any(|(key, _)| key == "BROWSER")
            && let Some(mcp) = &mcp
            && mcp.command != "cargo"
        {
            env.push((
                "BROWSER".into(),
                String::from(vmux_process::BrowserCommand::from((
                    Path::new(&mcp.command),
                    message.session_id.0.as_str(),
                    message.anchor.0,
                ))),
            ));
        }
        Self::SpawnAcpAgentWithMcp(Box::new(AcpSpawnWithMcp {
            sid: message.session_id.0.clone(),
            agent_id: message.agent_id.0.clone(),
            command: message.launch.command.clone(),
            args: message.launch.args.clone(),
            env,
            cwd: message.cwd.0.to_string_lossy().into_owned(),
            anchor: message.anchor.0,
            mcp_command: mcp.as_ref().map(|mcp| mcp.command.clone()),
            mcp_args: mcp.map(|mcp| mcp.args).unwrap_or_default(),
            managed_mcp_servers: message.managed_mcp_servers,
            resume_acp_session_id: message.resume.map(|resume| resume.0.clone()),
        }))
    }
}

impl From<(InstallPhase, Option<u8>, &str)> for InstallState {
    fn from((phase, pct, message): (InstallPhase, Option<u8>, &str)) -> Self {
        if matches!(phase, InstallPhase::Done) {
            Self {
                pct: None,
                message: vmux_i18n::translate("agent-starting"),
            }
        } else {
            Self {
                pct,
                message: message.to_string(),
            }
        }
    }
}

#[cfg(test)]
impl InstallState {
    pub(super) fn from_phase(phase: InstallPhase, pct: Option<u8>, message: &str) -> Self {
        Self::from((phase, pct, message))
    }

    pub(super) fn preparing() -> Self {
        Self {
            pct: None,
            message: vmux_i18n::translate("agent-preparing"),
        }
    }
}

impl From<(&PackageDist, Option<&str>)> for PackageDist {
    fn from((dist, version): (&PackageDist, Option<&str>)) -> Self {
        let package = match version.map(str::trim) {
            Some(version) if !version.is_empty() => {
                let package = match dist.package.rfind('@') {
                    Some(at) if at > 0 => dist.package.get(..at).unwrap_or(&dist.package),
                    _ => &dist.package,
                };
                format!("{package}@{version}")
            }
            _ => dist.package.clone(),
        };
        Self {
            package,
            args: dist.args.clone(),
            env: dist.env.clone(),
        }
    }
}

impl<'a> From<&'a BinaryTarget> for &'a str {
    fn from(target: &'a BinaryTarget) -> Self {
        let path = target
            .archive
            .split(['?', '#'])
            .next()
            .unwrap_or(&target.archive);
        path.rsplit('/')
            .find(|segment| !segment.is_empty())
            .unwrap_or("archive")
    }
}

impl TryFrom<(&BinaryTarget, &Path, &str)> for ResolvedAgent {
    type Error = String;

    fn try_from(
        (target, package_dir, archive): (&BinaryTarget, &Path, &str),
    ) -> Result<Self, String> {
        let stripped = target
            .cmd
            .trim_start_matches("./")
            .trim_start_matches(".\\");
        let relative = PackagePath::try_from(stripped.replace('\\', "/").as_str())
            .map_err(|error| error.to_string())?;
        let path = match ArchiveKind::from(archive) {
            ArchiveKind::TarGz | ArchiveKind::Zip => {
                package_dir.join(AsRef::<Path>::as_ref(&relative))
            }
            ArchiveKind::Gz | ArchiveKind::Raw => package_dir.join(CommandBasename::from(target).0),
        };
        Ok(Self {
            command: path.to_string_lossy().into_owned(),
            args: target.args.clone(),
            env: target
                .env
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
            path_prepend: None,
            package_added: false,
        })
    }
}

pub(super) struct CommandBasename<'a>(pub(super) &'a str);

impl<'a> From<&'a BinaryTarget> for CommandBasename<'a> {
    fn from(target: &'a BinaryTarget) -> Self {
        let relative = target
            .cmd
            .trim_start_matches("./")
            .trim_start_matches(".\\");
        Self(
            Path::new(relative)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(relative),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_spec_pins_version_when_present() {
        let scoped = PackageDist {
            package: "@scope/pkg".to_string(),
            args: Vec::new(),
            env: Default::default(),
        };
        let plain = PackageDist {
            package: "pkg".to_string(),
            args: Vec::new(),
            env: Default::default(),
        };
        assert_eq!(PackageDist::from((&scoped, None)).package, "@scope/pkg");
        assert_eq!(
            PackageDist::from((&scoped, Some("1.2.3"))).package,
            "@scope/pkg@1.2.3"
        );
        assert_eq!(PackageDist::from((&plain, Some("  "))).package, "pkg");
        assert_eq!(
            PackageDist::from((&plain, Some("1.0.0"))).package,
            "pkg@1.0.0"
        );
    }

    #[test]
    fn package_spec_replaces_a_baked_registry_version() {
        let scoped = PackageDist {
            package: "@scope/pkg@1.1.9".to_string(),
            args: Vec::new(),
            env: Default::default(),
        };
        let plain = PackageDist {
            package: "pkg@1.1.9".to_string(),
            args: Vec::new(),
            env: Default::default(),
        };
        assert_eq!(
            PackageDist::from((&scoped, Some("1.1.8"))).package,
            "@scope/pkg@1.1.8"
        );
        assert_eq!(
            PackageDist::from((&plain, Some("1.1.8"))).package,
            "pkg@1.1.8"
        );
        assert_eq!(
            PackageDist::from((&scoped, None)).package,
            "@scope/pkg@1.1.9"
        );
    }

    #[test]
    fn cmd_basename_strips_prefix_and_dirs() {
        for (command, expected) in [
            ("./vibe", "vibe"),
            ("vibe", "vibe"),
            ("./bin/agent", "agent"),
        ] {
            let target = BinaryTarget {
                archive: String::new(),
                cmd: command.to_string(),
                sha256: None,
                args: Vec::new(),
                env: Default::default(),
            };
            assert_eq!(CommandBasename::from(&target).0, expected);
        }
    }

    #[test]
    fn archive_filename_takes_last_segment() {
        for (archive, expected) in [
            (
                "https://x/y/vibe-darwin-arm64.tar.gz",
                "vibe-darwin-arm64.tar.gz",
            ),
            ("https://x/y/bin.zip?token=1", "bin.zip"),
        ] {
            let target = BinaryTarget {
                archive: archive.to_string(),
                cmd: String::new(),
                sha256: None,
                args: Vec::new(),
                env: Default::default(),
            };
            assert_eq!(<&str>::from(&target), expected);
        }
    }

    #[test]
    fn resolved_cmd_path_by_archive_kind() {
        let pkg = Path::new("/pkg");
        let tar = BinaryTarget {
            archive: "https://x/a.tar.gz".into(),
            cmd: "./bin/agent".into(),
            sha256: None,
            args: vec![],
            env: Default::default(),
        };
        assert_eq!(
            ResolvedAgent::try_from((&tar, pkg, "a.tar.gz"))
                .unwrap()
                .command,
            "/pkg/bin/agent"
        );
        let gz = BinaryTarget {
            archive: "https://x/a.gz".into(),
            cmd: "./agent".into(),
            sha256: None,
            args: vec![],
            env: Default::default(),
        };
        assert_eq!(
            ResolvedAgent::try_from((&gz, pkg, "a.gz")).unwrap().command,
            "/pkg/agent"
        );
        let escaping = BinaryTarget {
            archive: "https://x/a.tar.gz".into(),
            cmd: "../agent".into(),
            sha256: None,
            args: vec![],
            env: Default::default(),
        };
        assert!(ResolvedAgent::try_from((&escaping, pkg, "a.tar.gz")).is_err());
    }
}
