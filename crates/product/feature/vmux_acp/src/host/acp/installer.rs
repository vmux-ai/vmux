use std::path::{Path, PathBuf};

use serde::{Deserialize, de};
use vmux_api::protocol::{AcpSpawnWithMcp, ClientMessage, ManagedMcpServer};
use vmux_contract::event::InstallPhase;
use vmux_contract::session::{AgentId, SessionId};
use vmux_ecs::{Cwd, ProcessAnchor};
use vmux_os::installer::archive::ArchiveKind;
use vmux_os::installer::package_path::{PackagePath, Sha256Digest};

use super::environment::AcpEnvConfig;
use super::mcp::McpLaunchSpec;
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

pub(super) struct SpawnMessage {
    pub(super) launch: AcpLaunch,
    pub(super) default_shell: Option<String>,
    pub(super) env_config: AcpEnvConfig,
}

impl SpawnMessage {
    pub(super) fn build(
        &self,
        session_id: &SessionId,
        agent_id: &AgentId,
        cwd: &Cwd,
        anchor: &ProcessAnchor,
        resume: Option<&AcpSessionId>,
        managed_mcp_servers: Vec<ManagedMcpServer>,
    ) -> ClientMessage {
        let spec = if self.env_config.builtin_mcp {
            let shell = self
                .default_shell
                .as_deref()
                .or(self.env_config.shell.as_deref())
                .unwrap_or_default();
            McpLaunchSpec::acp(&cwd.0, anchor.0, shell)
        } else {
            McpLaunchSpec::proxy(&cwd.0)
        };
        let mcp = spec
            .resolve()
            .inspect_err(|e| tracing::warn!("acp: vmux sidecar unresolved: {e}"))
            .ok();
        let profile = vmux_profile::Profile::current().id().to_string();
        let mut env = self.launch.env.clone();
        env.retain(|(key, _)| key != "VMUX_ANCHOR" && key != "VMUX_PROFILE");
        env.push(("VMUX_ANCHOR".to_string(), anchor.0.to_string()));
        env.push(("VMUX_PROFILE".to_string(), profile));
        if let Some(dir) = McpLaunchSpec::sidecar_dir() {
            let sep = PathSeparator::from(()).0;
            let dir_text = dir.to_string_lossy().into_owned();
            let existing = env
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case("PATH"))
                .map(|(_, value)| value.clone())
                .or_else(|| {
                    vmux_path::Executable::system_path_env()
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
                String::from(vmux_process::BrowserCommand::for_launch(
                    Path::new(&mcp.command),
                    &session_id.0,
                    anchor.0,
                )),
            ));
        }
        ClientMessage::SpawnAcpAgentWithMcp(Box::new(AcpSpawnWithMcp {
            sid: session_id.0.clone(),
            agent_id: agent_id.0.clone(),
            command: self.launch.command.clone(),
            args: self.launch.args.clone(),
            env,
            cwd: cwd.0.to_string_lossy().into_owned(),
            anchor: anchor.0,
            mcp_command: mcp.as_ref().map(|mcp| mcp.command.clone()),
            mcp_args: mcp.map(|mcp| mcp.args).unwrap_or_default(),
            managed_mcp_servers,
            resume_acp_session_id: resume.map(|resume| resume.0.clone()),
        }))
    }
}

impl InstallState {
    pub(super) fn from_phase(phase: InstallPhase, pct: Option<u8>, message: &str) -> Self {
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

    pub(super) fn preparing() -> Self {
        Self {
            pct: None,
            message: vmux_i18n::translate("agent-preparing"),
        }
    }
}

impl PackageDist {
    pub(super) fn spec(&self, version: Option<&str>) -> String {
        match version.map(str::trim) {
            Some(version) if !version.is_empty() => {
                let package = match self.package.rfind('@') {
                    Some(at) if at > 0 => self.package.get(..at).unwrap_or(&self.package),
                    _ => &self.package,
                };
                format!("{package}@{version}")
            }
            _ => self.package.clone(),
        }
    }
}

impl BinaryTarget {
    pub(super) fn deserialize_sha256<'de, D>(
        deserializer: D,
    ) -> Result<Option<Sha256Digest>, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = Option::<String>::deserialize(deserializer)?;
        value
            .map(|value| Sha256Digest::try_from(value.as_str()).map_err(de::Error::custom))
            .transpose()
    }

    pub(super) fn serialize_sha256<S>(
        value: &Option<Sha256Digest>,
        serializer: S,
    ) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match value {
            Some(digest) => serializer.serialize_some(digest.as_ref()),
            None => serializer.serialize_none(),
        }
    }

    pub(super) fn archive_filename(&self) -> &str {
        let path = self
            .archive
            .split(['?', '#'])
            .next()
            .unwrap_or(&self.archive);
        path.rsplit('/')
            .find(|segment| !segment.is_empty())
            .unwrap_or("archive")
    }

    pub(super) fn command_path(
        &self,
        package_dir: &Path,
        archive: &str,
    ) -> Result<PathBuf, String> {
        let stripped = self.cmd.trim_start_matches("./").trim_start_matches(".\\");
        let relative = PackagePath::try_from(stripped.replace('\\', "/").as_str())
            .map_err(|error| error.to_string())?;
        match ArchiveKind::from(archive) {
            ArchiveKind::TarGz | ArchiveKind::Zip => {
                Ok(package_dir.join(AsRef::<Path>::as_ref(&relative)))
            }
            ArchiveKind::Gz | ArchiveKind::Raw => {
                Ok(package_dir.join(CommandBasename::from(self).0))
            }
        }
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
        assert_eq!(scoped.spec(None), "@scope/pkg");
        assert_eq!(scoped.spec(Some("1.2.3")), "@scope/pkg@1.2.3");
        assert_eq!(plain.spec(Some("  ")), "pkg");
        assert_eq!(plain.spec(Some("1.0.0")), "pkg@1.0.0");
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
        assert_eq!(scoped.spec(Some("1.1.8")), "@scope/pkg@1.1.8");
        assert_eq!(plain.spec(Some("1.1.8")), "pkg@1.1.8");
        assert_eq!(scoped.spec(None), "@scope/pkg@1.1.9");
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
            assert_eq!(target.archive_filename(), expected);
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
            tar.command_path(pkg, "a.tar.gz").unwrap(),
            Path::new("/pkg/bin/agent")
        );
        let gz = BinaryTarget {
            archive: "https://x/a.gz".into(),
            cmd: "./agent".into(),
            sha256: None,
            args: vec![],
            env: Default::default(),
        };
        assert_eq!(
            gz.command_path(pkg, "a.gz").unwrap(),
            Path::new("/pkg/agent")
        );
        let escaping = BinaryTarget {
            archive: "https://x/a.tar.gz".into(),
            cmd: "../agent".into(),
            sha256: None,
            args: vec![],
            env: Default::default(),
        };
        assert!(escaping.command_path(pkg, "a.tar.gz").is_err());
    }
}
