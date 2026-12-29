use std::collections::HashSet;
use std::path::PathBuf;
use std::{env, mem};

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

impl LoopbackEndpoint<'_> {
    pub(in crate::host) fn env_value<'a>(var: &str, env: &'a AcpEnvConfig) -> Option<&'a str> {
        match var {
            "VMUX_OLLAMA_URL" => env.ollama_url.as_deref(),
            "OLLAMA_HOST" => env.ollama_host.as_deref(),
            "VMUX_LMSTUDIO_URL" => env.lmstudio_url.as_deref(),
            _ => None,
        }
    }

    pub(in crate::host) fn env_allows(
        vars: &[&str],
        config: Option<&crate::AcpAgentConfig>,
        env: Option<&AcpEnvConfig>,
    ) -> bool {
        let config_env = config.map(|cfg| cfg.env.as_slice()).unwrap_or_default();
        for var in vars {
            if config_env.iter().any(|(key, value)| {
                key.eq_ignore_ascii_case(var)
                    && !value.trim().is_empty()
                    && !LoopbackEndpoint(value).is_valid()
            }) {
                return false;
            }
            if let Some(value) = env.and_then(|env| Self::env_value(var, env))
                && !value.trim().is_empty()
                && !LoopbackEndpoint(value).is_valid()
            {
                return false;
            }
        }
        true
    }

    pub(in crate::host) fn is_llm_base_url_key(key: &str) -> bool {
        "OPENAI_BASE_URL|OPENAI_API_BASE|ANTHROPIC_BASE_URL|OLLAMA_HOST|OLLAMA_BASE_URL|VMUX_OLLAMA_URL|VMUX_LMSTUDIO_URL|LMSTUDIO_BASE_URL|GEMINI_BASE_URL|MISTRAL_BASE_URL|MISTRAL_API_BASE|LITELLM_BASE_URL|LLM_BASE_URL|API_BASE_URL|BASE_URL"
            .split('|')
            .any(|candidate| key.eq_ignore_ascii_case(candidate))
    }

    pub(in crate::host) fn is_valid(&self) -> bool {
        let trimmed = self.0.trim();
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

pub(super) struct AcpEnvironment(Vec<(String, String)>);

impl AcpEnvironment {
    pub(super) fn build(
        mut base: Vec<(String, String)>,
        login_env: &[(String, String)],
        path_prepend: Option<String>,
    ) -> Self {
        base.extend(login_env.iter().cloned());
        let mut environment = Self(base);
        environment.deduplicate();
        environment.prepend_path(path_prepend);
        environment
    }

    pub(super) fn catalog(
        base: Vec<(String, String)>,
        login_env: &[(String, String)],
        path_prepend: Option<String>,
    ) -> Self {
        let login_env = login_env
            .iter()
            .filter(|(key, _)| CatalogVariable(key).is_allowed())
            .cloned()
            .collect::<Vec<_>>();
        Self::build(base, &login_env, path_prepend)
    }

    fn prepend_path(&mut self, prepend: Option<String>) {
        let Some(directory) = prepend else {
            return;
        };
        let sep = PathSeparator::from(()).0;
        let existing = self
            .0
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case("PATH"))
            .map(|(_, value)| value.clone())
            .or_else(|| {
                vmux_path::Executable::system_path_env()
                    .map(|value| value.to_string_lossy().into_owned())
            })
            .filter(|value| !value.is_empty());
        let path = match existing {
            Some(existing) => format!("{directory}{sep}{existing}"),
            None => directory,
        };
        self.0.retain(|(key, _)| !key.eq_ignore_ascii_case("PATH"));
        self.0.push(("PATH".to_string(), path));
    }

    fn deduplicate(&mut self) {
        let mut seen = HashSet::new();
        let mut environment = Vec::with_capacity(self.0.len());
        for (key, value) in mem::take(&mut self.0).into_iter().rev() {
            if seen.insert(key.clone()) {
                environment.push((key, value));
            }
        }
        environment.reverse();
        self.0 = environment;
    }
}

impl From<AcpEnvironment> for Vec<(String, String)> {
    fn from(environment: AcpEnvironment) -> Self {
        environment.0
    }
}

struct CatalogVariable<'a>(&'a str);

impl CatalogVariable<'_> {
    fn is_allowed(&self) -> bool {
        matches!(
            self.0,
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
        ) || self.0.starts_with("LC_")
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
        let environment = Vec::from(AcpEnvironment::build(base, &login, None));

        assert!(environment.contains(&("MISTRAL_API_KEY".into(), "real-key".into())));
        assert!(environment.contains(&("KEEP".into(), "1".into())));
        assert!(environment.contains(&("PATH".into(), "/login/bin".into())));
    }

    #[test]
    fn managed_binary_precedes_login_path() {
        let login = vec![("PATH".into(), "/login/bin".into())];
        let environment = Vec::from(AcpEnvironment::build(
            Vec::new(),
            &login,
            Some("/managed/node/bin".to_string()),
        ));

        assert!(environment.contains(&("PATH".into(), "/managed/node/bin:/login/bin".into())));
    }

    #[test]
    fn managed_binary_uses_environment_path() {
        let environment = Vec::from(AcpEnvironment::build(
            vec![("PATH".into(), "/from/login".into())],
            &[],
            Some("/managed".to_string()),
        ));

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
        let environment = Vec::from(AcpEnvironment::catalog(base, &login, None));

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
