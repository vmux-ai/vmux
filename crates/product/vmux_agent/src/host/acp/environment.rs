use std::collections::HashSet;
use std::env;
use std::ffi::OsString;
use std::path::PathBuf;

use bevy_ecs::prelude::Resource;

use crate::platform::PathSeparator;

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::host) struct AcpEnvConfig {
    pub(in crate::host) builtin_mcp: bool,
    pub(in crate::host) shell: Option<String>,
    pub(in crate::host) demo_isolated: bool,
    pub(in crate::host) codex_home: Option<PathBuf>,
    pub(in crate::host) claude_config_dir: Option<PathBuf>,
    pub(in crate::host) vibe_home: Option<PathBuf>,
    pub(in crate::host) mistral_vibe_session_root: Option<PathBuf>,
    pub(in crate::host) ollama_url: Option<String>,
    pub(in crate::host) ollama_host: Option<String>,
    pub(in crate::host) lmstudio_url: Option<String>,
}

pub(in crate::host) struct ProcessAcpEnv;

impl From<ProcessAcpEnv> for AcpEnvConfig {
    fn from(_: ProcessAcpEnv) -> Self {
        let mut config = Self::default();
        for (key, value) in env::vars_os() {
            let Some(name) = key.to_str() else {
                continue;
            };
            match name {
                "VMUX_ACP_BUILTIN_MCP" => config.builtin_mcp = value == "1",
                "SHELL" => config.shell = value.into_string().ok(),
                "VMUX_DEMO_ISOLATED" => {
                    config.demo_isolated = value == "1" || value.eq_ignore_ascii_case("true");
                }
                "CODEX_HOME" => config.codex_home = Some(PathBuf::from(value)),
                "CLAUDE_CONFIG_DIR" => config.claude_config_dir = Some(PathBuf::from(value)),
                "VIBE_HOME" => config.vibe_home = Some(PathBuf::from(value)),
                "MISTRAL_VIBE_SESSION_ROOT" => {
                    config.mistral_vibe_session_root = Some(PathBuf::from(value));
                }
                "VMUX_OLLAMA_URL" => config.ollama_url = value.into_string().ok(),
                "OLLAMA_HOST" => config.ollama_host = value.into_string().ok(),
                "VMUX_LMSTUDIO_URL" => config.lmstudio_url = value.into_string().ok(),
                _ => {}
            }
        }
        config
    }
}

pub(in crate::host) struct LoopbackEndpoint<'a>(pub(in crate::host) &'a str);

impl From<LoopbackEndpoint<'_>> for bool {
    fn from(endpoint: LoopbackEndpoint<'_>) -> Self {
        let trimmed = endpoint.0.trim();
        if trimmed.is_empty() {
            return false;
        }
        let candidate = if trimmed.contains("://") {
            trimmed.to_string()
        } else {
            format!("http://{trimmed}")
        };
        let Ok(url) = url::Url::parse(&candidate) else {
            return false;
        };
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return false;
        }
        match url.host() {
            Some(url::Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        }
    }
}

pub(super) struct AcpEnvironment(pub(super) Vec<(String, String)>);

impl From<(Vec<(String, String)>, &[(String, String)], Option<String>)> for AcpEnvironment {
    fn from(
        (mut base, login_env, path_prepend): (
            Vec<(String, String)>,
            &[(String, String)],
            Option<String>,
        ),
    ) -> Self {
        base.extend(login_env.iter().cloned());
        let mut seen = HashSet::new();
        let mut environment = Vec::with_capacity(base.len());
        for (key, value) in base.into_iter().rev() {
            if seen.insert(key.clone()) {
                environment.push((key, value));
            }
        }
        environment.reverse();
        if let Some(directory) = path_prepend {
            let sep = PathSeparator::from(()).0;
            let existing = environment
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case("PATH"))
                .map(|(_, value)| value.clone())
                .or_else(|| {
                    Option::<OsString>::from(vmux_path::SystemPathEnv)
                        .map(|value| value.to_string_lossy().into_owned())
                })
                .filter(|value| !value.is_empty());
            let path = match existing {
                Some(existing) => format!("{directory}{sep}{existing}"),
                None => directory,
            };
            environment.retain(|(key, _)| !key.eq_ignore_ascii_case("PATH"));
            environment.push(("PATH".to_string(), path));
        }
        Self(environment)
    }
}

pub(super) struct CatalogEnvironment(pub(super) Vec<(String, String)>);

impl From<(Vec<(String, String)>, &[(String, String)], Option<String>)> for CatalogEnvironment {
    fn from(
        (base, login_env, path_prepend): (
            Vec<(String, String)>,
            &[(String, String)],
            Option<String>,
        ),
    ) -> Self {
        let login_env = login_env
            .iter()
            .filter(|(key, _)| {
                matches!(
                    key.as_str(),
                    "HOME"
                        | "PATH"
                        | "TMPDIR"
                        | "LANG"
                        | "USER"
                        | "LOGNAME"
                        | "SHELL"
                        | "XDG_CONFIG_HOME"
                        | "XDG_CACHE_HOME"
                        | "XDG_DATA_HOME"
                        | "XDG_STATE_HOME"
                ) || key.starts_with("LC_")
            })
            .cloned()
            .collect::<Vec<_>>();
        Self(AcpEnvironment::from((base, login_env.as_slice(), path_prepend)).0)
    }
}

impl From<AcpEnvironment> for Vec<(String, String)> {
    fn from(environment: AcpEnvironment) -> Self {
        environment.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_environment_overrides_registry_environment() {
        let base = vec![
            ("MISTRAL_API_KEY".into(), String::new()),
            ("KEEP".into(), "1".into()),
        ];
        let login = vec![
            ("MISTRAL_API_KEY".into(), "real-key".into()),
            ("PATH".into(), "/login/bin".into()),
        ];
        let environment = Vec::from(AcpEnvironment::from((base, login.as_slice(), None)));

        assert!(environment.contains(&("MISTRAL_API_KEY".into(), "real-key".into())));
        assert!(environment.contains(&("KEEP".into(), "1".into())));
        assert!(environment.contains(&("PATH".into(), "/login/bin".into())));
    }

    #[test]
    fn managed_binary_precedes_login_path() {
        let login = vec![("PATH".into(), "/login/bin".into())];
        let environment = Vec::from(AcpEnvironment::from((
            Vec::new(),
            login.as_slice(),
            Some("/managed/node/bin".to_string()),
        )));

        assert!(environment.contains(&("PATH".into(), "/managed/node/bin:/login/bin".into())));
    }

    #[test]
    fn managed_binary_uses_environment_path() {
        let environment = Vec::from(AcpEnvironment::from((
            vec![("PATH".into(), "/from/login".into())],
            [].as_slice(),
            Some("/managed".to_string()),
        )));

        assert!(environment.contains(&("PATH".into(), "/managed:/from/login".into())));
    }

    #[test]
    fn catalog_environment_keeps_explicit_values_and_drops_login_credentials() {
        let base = vec![("MISTRAL_API_KEY".into(), "configured".into())];
        let login = vec![
            ("MISTRAL_API_KEY".into(), "inherited".into()),
            ("AWS_SECRET_ACCESS_KEY".into(), "secret".into()),
            ("HOME".into(), "/home/test".into()),
            ("PATH".into(), "/login/bin".into()),
        ];
        let environment = CatalogEnvironment::from((base, login.as_slice(), None)).0;

        assert!(environment.contains(&("MISTRAL_API_KEY".into(), "configured".into())));
        assert!(environment.contains(&("HOME".into(), "/home/test".into())));
        assert!(environment.contains(&("PATH".into(), "/login/bin".into())));
        assert!(
            !environment
                .iter()
                .any(|(key, _)| key == "AWS_SECRET_ACCESS_KEY")
        );
        assert!(!environment.contains(&("MISTRAL_API_KEY".into(), "inherited".into())));
    }
}
