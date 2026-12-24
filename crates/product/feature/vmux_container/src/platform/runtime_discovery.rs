use serde::{Deserialize, Serialize};

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) enum ContainerRuntimeKind {
    DockerHostEnv,
    DockerDesktop,
    DockerDaemon,
    DockerRootless,
    PodmanRootless,
    PodmanSystem,
    PodmanMachine,
    RancherDesktop,
    Colima,
    Lima,
    Wsl2Docker,
    Wsl2Podman,
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) enum RuntimeTransport {
    UnixSocket,
    NamedPipe,
    Tcp,
    CliBridge,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DiscoveredRuntime {
    #[cfg(test)]
    pub(crate) kind: ContainerRuntimeKind,
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows", test))]
    pub(crate) transport: RuntimeTransport,
    pub(crate) endpoint: String,
    #[cfg(any(target_os = "windows", test))]
    pub(crate) cli: Option<String>,
}

#[cfg(any(target_os = "linux", test))]
impl DiscoveredRuntime {
    fn unix(
        endpoint: String,
        #[cfg(test)] kind: ContainerRuntimeKind,
        #[cfg(test)] cli: &str,
    ) -> Self {
        Self {
            #[cfg(test)]
            kind,
            transport: RuntimeTransport::UnixSocket,
            endpoint,
            #[cfg(test)]
            cli: Some(cli.to_string()),
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows", test))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DockerHostEndpoint(pub(crate) Option<DiscoveredRuntime>);

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows", test))]
impl From<&str> for DockerHostEndpoint {
    fn from(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Self(None);
        }
        if let Some(rest) = trimmed.strip_prefix("unix://") {
            let path = rest.trim();
            if path.is_empty() {
                return Self(None);
            }
            return Self(Some(DiscoveredRuntime {
                #[cfg(test)]
                kind: ContainerRuntimeKind::DockerHostEnv,
                transport: RuntimeTransport::UnixSocket,
                endpoint: path.to_string(),
                #[cfg(any(target_os = "windows", test))]
                cli: Some("docker".to_string()),
            }));
        }
        if let Some(rest) = trimmed.strip_prefix("npipe://") {
            let normalized = NormalizedNamedPipe::from(rest).0;
            if normalized.is_empty() {
                return Self(None);
            }
            return Self(Some(DiscoveredRuntime {
                #[cfg(test)]
                kind: ContainerRuntimeKind::DockerHostEnv,
                transport: RuntimeTransport::NamedPipe,
                endpoint: normalized,
                #[cfg(any(target_os = "windows", test))]
                cli: Some("docker.exe".to_string()),
            }));
        }
        if trimmed.starts_with("tcp://")
            || trimmed.starts_with("http://")
            || trimmed.starts_with("https://")
        {
            return Self(Some(DiscoveredRuntime {
                #[cfg(test)]
                kind: ContainerRuntimeKind::DockerHostEnv,
                transport: RuntimeTransport::Tcp,
                endpoint: trimmed.to_string(),
                #[cfg(any(target_os = "windows", test))]
                cli: Some("docker".to_string()),
            }));
        }
        if trimmed.starts_with("//./pipe/") || trimmed.starts_with(r"\\.\pipe\") {
            return Self(Some(DiscoveredRuntime {
                #[cfg(test)]
                kind: ContainerRuntimeKind::DockerHostEnv,
                transport: RuntimeTransport::NamedPipe,
                endpoint: NormalizedNamedPipe::from(trimmed).0,
                #[cfg(any(target_os = "windows", test))]
                cli: Some("docker.exe".to_string()),
            }));
        }
        if trimmed.starts_with('/') {
            return Self(Some(DiscoveredRuntime {
                #[cfg(test)]
                kind: ContainerRuntimeKind::DockerHostEnv,
                transport: RuntimeTransport::UnixSocket,
                endpoint: trimmed.to_string(),
                #[cfg(any(target_os = "windows", test))]
                cli: Some("docker".to_string()),
            }));
        }
        Self(None)
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows", test))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct NormalizedNamedPipe(pub(crate) String);

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows", test))]
impl From<&str> for NormalizedNamedPipe {
    fn from(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Self(String::new());
        }
        let slash = trimmed.replace('\\', "/");
        let pipe_name = slash
            .strip_prefix("//./pipe/")
            .or_else(|| slash.strip_prefix("/./pipe/"))
            .or_else(|| slash.strip_prefix("pipe/"))
            .unwrap_or(&slash)
            .trim_start_matches('/');
        if pipe_name.is_empty() {
            return Self(String::new());
        }
        Self(format!("//./pipe/{pipe_name}"))
    }
}

#[cfg(any(target_os = "windows", test))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32PipePath(pub(crate) Vec<u16>);

#[cfg(any(target_os = "windows", test))]
impl From<&str> for Win32PipePath {
    fn from(endpoint: &str) -> Self {
        let normalized = NormalizedNamedPipe::from(endpoint).0;
        let win_path = normalized.replace('/', r"\");
        let mut units: Vec<u16> = win_path.encode_utf16().filter(|&u| u != 0).collect();
        units.push(0);
        Self(units)
    }
}

#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxRuntimeEnv {
    pub(crate) docker_host: Option<String>,
    pub(crate) xdg_runtime_dir: Option<String>,
    pub(crate) home: Option<String>,
    pub(crate) uid: Option<u32>,
}

#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxRuntimeCandidates(pub(crate) Vec<DiscoveredRuntime>);

#[cfg(any(target_os = "linux", test))]
impl LinuxRuntimeEnv {
    fn append_home_candidates(&self, candidates: &mut Vec<DiscoveredRuntime>) {
        let Some(home) = self
            .home
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.trim_end_matches('/'))
        else {
            return;
        };
        candidates.push(DiscoveredRuntime::unix(
            format!("{home}/.colima/default/docker.sock"),
            #[cfg(test)]
            ContainerRuntimeKind::Colima,
            #[cfg(test)]
            "docker",
        ));
        candidates.push(DiscoveredRuntime::unix(
            format!("{home}/.config/colima/default/docker.sock"),
            #[cfg(test)]
            ContainerRuntimeKind::Colima,
            #[cfg(test)]
            "docker",
        ));
        candidates.push(DiscoveredRuntime::unix(
            format!("{home}/.lima/docker/sock/docker.sock"),
            #[cfg(test)]
            ContainerRuntimeKind::Lima,
            #[cfg(test)]
            "docker",
        ));
        candidates.push(DiscoveredRuntime::unix(
            format!("{home}/.lima/default/sock/docker.sock"),
            #[cfg(test)]
            ContainerRuntimeKind::Lima,
            #[cfg(test)]
            "docker",
        ));
    }
}

#[cfg(any(target_os = "linux", test))]
impl From<&LinuxRuntimeEnv> for LinuxRuntimeCandidates {
    fn from(env: &LinuxRuntimeEnv) -> Self {
        let mut candidates = Vec::new();
        if let Some(host) = env.docker_host.as_deref()
            && let Some(parsed) = DockerHostEndpoint::from(host).0
        {
            candidates.push(parsed);
        }
        let runtime_dir = env
            .xdg_runtime_dir
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.trim_end_matches('/').to_string())
            .or_else(|| env.uid.map(|uid| format!("/run/user/{uid}")));
        if let Some(dir) = runtime_dir {
            candidates.push(DiscoveredRuntime::unix(
                format!("{dir}/podman/podman.sock"),
                #[cfg(test)]
                ContainerRuntimeKind::PodmanRootless,
                #[cfg(test)]
                "podman",
            ));
            candidates.push(DiscoveredRuntime::unix(
                format!("{dir}/docker.sock"),
                #[cfg(test)]
                ContainerRuntimeKind::DockerRootless,
                #[cfg(test)]
                "docker",
            ));
        }
        candidates.push(DiscoveredRuntime::unix(
            "/var/run/docker.sock".to_string(),
            #[cfg(test)]
            ContainerRuntimeKind::DockerDaemon,
            #[cfg(test)]
            "docker",
        ));
        candidates.push(DiscoveredRuntime::unix(
            "/run/docker.sock".to_string(),
            #[cfg(test)]
            ContainerRuntimeKind::DockerDaemon,
            #[cfg(test)]
            "docker",
        ));
        candidates.push(DiscoveredRuntime::unix(
            "/run/podman/podman.sock".to_string(),
            #[cfg(test)]
            ContainerRuntimeKind::PodmanSystem,
            #[cfg(test)]
            "podman",
        ));
        env.append_home_candidates(&mut candidates);
        let mut deduped = Vec::with_capacity(candidates.len());
        for candidate in candidates {
            if !deduped
                .iter()
                .any(|existing: &DiscoveredRuntime| existing.endpoint == candidate.endpoint)
            {
                deduped.push(candidate);
            }
        }
        Self(deduped)
    }
}

#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct MacosRuntimeEnv {
    pub(crate) docker_host: Option<String>,
    pub(crate) home: Option<String>,
}

#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct MacosRuntimeCandidates(pub(crate) Vec<DiscoveredRuntime>);

#[cfg(any(target_os = "macos", test))]
impl From<&MacosRuntimeEnv> for MacosRuntimeCandidates {
    fn from(env: &MacosRuntimeEnv) -> Self {
        let mut candidates = Vec::new();
        if let Some(host) = env.docker_host.as_deref()
            && let Some(parsed) = DockerHostEndpoint::from(host).0
        {
            candidates.push(parsed);
        }
        if let Some(home) = env
            .home
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.trim_end_matches('/'))
        {
            candidates.push(DiscoveredRuntime {
                #[cfg(test)]
                kind: ContainerRuntimeKind::DockerDesktop,
                transport: RuntimeTransport::UnixSocket,
                endpoint: format!("{home}/.docker/run/docker.sock"),
                #[cfg(test)]
                cli: Some("docker".to_string()),
            });
            candidates.push(DiscoveredRuntime {
                #[cfg(test)]
                kind: ContainerRuntimeKind::Colima,
                transport: RuntimeTransport::UnixSocket,
                endpoint: format!("{home}/.colima/default/docker.sock"),
                #[cfg(test)]
                cli: Some("docker".to_string()),
            });
            candidates.push(DiscoveredRuntime {
                #[cfg(test)]
                kind: ContainerRuntimeKind::Lima,
                transport: RuntimeTransport::UnixSocket,
                endpoint: format!("{home}/.lima/docker/sock/docker.sock"),
                #[cfg(test)]
                cli: Some("docker".to_string()),
            });
            candidates.push(DiscoveredRuntime {
                #[cfg(test)]
                kind: ContainerRuntimeKind::RancherDesktop,
                transport: RuntimeTransport::UnixSocket,
                endpoint: format!("{home}/.rd/docker.sock"),
                #[cfg(test)]
                cli: Some("docker".to_string()),
            });
        }
        candidates.push(DiscoveredRuntime {
            #[cfg(test)]
            kind: ContainerRuntimeKind::DockerDaemon,
            transport: RuntimeTransport::UnixSocket,
            endpoint: "/var/run/docker.sock".to_string(),
            #[cfg(test)]
            cli: Some("docker".to_string()),
        });
        let mut deduped = Vec::with_capacity(candidates.len());
        for candidate in candidates {
            if !deduped
                .iter()
                .any(|existing: &DiscoveredRuntime| existing.endpoint == candidate.endpoint)
            {
                deduped.push(candidate);
            }
        }
        Self(deduped)
    }
}

#[cfg(any(target_os = "windows", test))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WindowsRuntimeEnv {
    pub(crate) docker_host: Option<String>,
    pub(crate) user_profile: Option<String>,
    pub(crate) local_app_data: Option<String>,
}

#[cfg(any(target_os = "windows", test))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WindowsRuntimeCandidates(pub(crate) Vec<DiscoveredRuntime>);

#[cfg(any(target_os = "windows", test))]
impl From<&WindowsRuntimeEnv> for WindowsRuntimeCandidates {
    fn from(env: &WindowsRuntimeEnv) -> Self {
        let mut candidates = Vec::new();
        if let Some(host) = env.docker_host.as_deref()
            && let Some(parsed) = DockerHostEndpoint::from(host).0
        {
            candidates.push(parsed);
        }
        candidates.push(DiscoveredRuntime {
            #[cfg(test)]
            kind: ContainerRuntimeKind::DockerDesktop,
            transport: RuntimeTransport::NamedPipe,
            endpoint: "//./pipe/docker_engine".to_string(),
            cli: Some("docker.exe".to_string()),
        });
        candidates.push(DiscoveredRuntime {
            #[cfg(test)]
            kind: ContainerRuntimeKind::DockerDesktop,
            transport: RuntimeTransport::NamedPipe,
            endpoint: "//./pipe/dockerDesktopLinuxEngine".to_string(),
            cli: Some("docker.exe".to_string()),
        });
        candidates.push(DiscoveredRuntime {
            #[cfg(test)]
            kind: ContainerRuntimeKind::PodmanMachine,
            transport: RuntimeTransport::NamedPipe,
            endpoint: "//./pipe/podman-machine-default".to_string(),
            cli: Some("podman.exe".to_string()),
        });
        candidates.push(DiscoveredRuntime {
            #[cfg(test)]
            kind: ContainerRuntimeKind::RancherDesktop,
            transport: RuntimeTransport::NamedPipe,
            endpoint: "//./pipe/rancher_desktop".to_string(),
            cli: Some("docker.exe".to_string()),
        });
        if let Some(profile) = env
            .user_profile
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.trim_end_matches(['\\', '/']))
        {
            candidates.push(DiscoveredRuntime {
                #[cfg(test)]
                kind: ContainerRuntimeKind::RancherDesktop,
                transport: RuntimeTransport::UnixSocket,
                endpoint: format!(r"{profile}\.rd\docker.sock"),
                cli: Some("docker.exe".to_string()),
            });
        }
        if let Some(local) = env
            .local_app_data
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.trim_end_matches(['\\', '/']))
        {
            candidates.push(DiscoveredRuntime {
                #[cfg(test)]
                kind: ContainerRuntimeKind::RancherDesktop,
                transport: RuntimeTransport::UnixSocket,
                endpoint: format!(r"{local}\rancher-desktop\docker.sock"),
                cli: Some("docker.exe".to_string()),
            });
        }
        candidates.push(DiscoveredRuntime {
            #[cfg(test)]
            kind: ContainerRuntimeKind::Wsl2Docker,
            transport: RuntimeTransport::CliBridge,
            endpoint: "wsl://docker.exe".to_string(),
            cli: Some("docker.exe".to_string()),
        });
        candidates.push(DiscoveredRuntime {
            #[cfg(test)]
            kind: ContainerRuntimeKind::Wsl2Podman,
            transport: RuntimeTransport::CliBridge,
            endpoint: "wsl://podman.exe".to_string(),
            cli: Some("podman.exe".to_string()),
        });
        let mut deduped = Vec::with_capacity(candidates.len());
        for candidate in candidates {
            if !deduped.iter().any(|existing: &DiscoveredRuntime| {
                existing.endpoint.eq_ignore_ascii_case(&candidate.endpoint)
            }) {
                deduped.push(candidate);
            }
        }
        Self(deduped)
    }
}

#[cfg(test)]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RuntimeSelection(pub(crate) Option<DiscoveredRuntime>);

#[cfg(test)]
impl From<(Vec<DiscoveredRuntime>, Vec<String>)> for RuntimeSelection {
    fn from((candidates, available): (Vec<DiscoveredRuntime>, Vec<String>)) -> Self {
        for candidate in candidates {
            let reachable = match candidate.transport {
                RuntimeTransport::Tcp => true,
                RuntimeTransport::NamedPipe => available
                    .iter()
                    .any(|entry| entry.eq_ignore_ascii_case(&candidate.endpoint)),
                RuntimeTransport::UnixSocket | RuntimeTransport::CliBridge => {
                    available.iter().any(|entry| entry == &candidate.endpoint)
                }
            };
            if reachable {
                return Self(Some(candidate));
            }
        }
        Self(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_candidates_prioritize_docker_host_then_rootless_then_system_then_vm() {
        let env = LinuxRuntimeEnv {
            docker_host: Some("unix:///custom/docker.sock".to_string()),
            xdg_runtime_dir: Some("/run/user/1000".to_string()),
            home: Some("/home/alice".to_string()),
            uid: Some(1000),
        };
        let list = LinuxRuntimeCandidates::from(&env).0;
        assert_eq!(list[0].kind, ContainerRuntimeKind::DockerHostEnv);
        assert_eq!(list[0].endpoint, "/custom/docker.sock");
        assert_eq!(list[1].kind, ContainerRuntimeKind::PodmanRootless);
        assert_eq!(list[1].endpoint, "/run/user/1000/podman/podman.sock");
        assert_eq!(list[2].kind, ContainerRuntimeKind::DockerRootless);
        assert_eq!(list[2].endpoint, "/run/user/1000/docker.sock");
        assert_eq!(list[3].kind, ContainerRuntimeKind::DockerDaemon);
        assert_eq!(list[3].endpoint, "/var/run/docker.sock");
        assert!(
            list.iter()
                .any(|item| item.kind == ContainerRuntimeKind::Colima
                    && item.endpoint == "/home/alice/.colima/default/docker.sock")
        );
        assert!(
            list.iter()
                .any(|item| item.kind == ContainerRuntimeKind::Lima
                    && item.endpoint == "/home/alice/.lima/docker/sock/docker.sock")
        );
    }

    #[test]
    fn linux_falls_back_to_uid_runtime_dir_and_deduplicates_docker_host() {
        let env = LinuxRuntimeEnv {
            docker_host: Some("unix:///var/run/docker.sock".to_string()),
            xdg_runtime_dir: None,
            home: None,
            uid: Some(1001),
        };
        let list = LinuxRuntimeCandidates::from(&env).0;
        assert_eq!(list[0].kind, ContainerRuntimeKind::DockerHostEnv);
        assert_eq!(list[0].endpoint, "/var/run/docker.sock");
        assert_eq!(
            list.iter()
                .filter(|item| item.endpoint == "/var/run/docker.sock")
                .count(),
            1
        );
        assert!(
            list.iter()
                .any(|item| item.endpoint == "/run/user/1001/podman/podman.sock")
        );
    }

    #[test]
    fn windows_candidates_prioritize_docker_host_then_docker_podman_rancher_and_wsl2() {
        let env = WindowsRuntimeEnv {
            docker_host: None,
            user_profile: Some(r"C:\Users\alice".to_string()),
            local_app_data: Some(r"C:\Users\alice\AppData\Local".to_string()),
        };
        let list = WindowsRuntimeCandidates::from(&env).0;
        assert_eq!(list[0].kind, ContainerRuntimeKind::DockerDesktop);
        assert_eq!(list[0].transport, RuntimeTransport::NamedPipe);
        assert_eq!(list[0].endpoint, "//./pipe/docker_engine");
        assert_eq!(list[1].endpoint, "//./pipe/dockerDesktopLinuxEngine");
        assert_eq!(list[2].kind, ContainerRuntimeKind::PodmanMachine);
        assert_eq!(list[2].endpoint, "//./pipe/podman-machine-default");
        assert_eq!(list[3].kind, ContainerRuntimeKind::RancherDesktop);
        assert_eq!(list[3].endpoint, "//./pipe/rancher_desktop");
        assert!(
            list.iter()
                .any(|item| item.kind == ContainerRuntimeKind::Wsl2Docker
                    && item.transport == RuntimeTransport::CliBridge
                    && item.cli.as_deref() == Some("docker.exe"))
        );
        assert!(
            list.iter()
                .any(|item| item.kind == ContainerRuntimeKind::Wsl2Podman
                    && item.transport == RuntimeTransport::CliBridge
                    && item.cli.as_deref() == Some("podman.exe"))
        );
    }

    #[test]
    fn docker_host_parses_npipe_tcp_and_unix_uris() {
        let npipe = DockerHostEndpoint::from("npipe:////./pipe/docker_engine")
            .0
            .unwrap();
        assert_eq!(npipe.transport, RuntimeTransport::NamedPipe);
        assert_eq!(npipe.endpoint, "//./pipe/docker_engine");

        let backslash_pipe = DockerHostEndpoint::from(r"\\.\pipe\podman-machine-default")
            .0
            .unwrap();
        assert_eq!(backslash_pipe.transport, RuntimeTransport::NamedPipe);
        assert_eq!(backslash_pipe.endpoint, "//./pipe/podman-machine-default");

        let tcp = DockerHostEndpoint::from("tcp://127.0.0.1:2375").0.unwrap();
        assert_eq!(tcp.transport, RuntimeTransport::Tcp);
        assert_eq!(tcp.endpoint, "tcp://127.0.0.1:2375");

        assert!(DockerHostEndpoint::from("   ").0.is_none());
    }

    #[test]
    fn selection_picks_highest_priority_available_runtime_across_platforms() {
        let linux_candidates = LinuxRuntimeCandidates::from(&LinuxRuntimeEnv {
            docker_host: None,
            xdg_runtime_dir: Some("/run/user/1000".to_string()),
            home: Some("/home/dev".to_string()),
            uid: Some(1000),
        })
        .0;
        let selected = RuntimeSelection::from((
            linux_candidates.clone(),
            vec![
                "/var/run/docker.sock".to_string(),
                "/run/user/1000/podman/podman.sock".to_string(),
            ],
        ))
        .0
        .unwrap();
        assert_eq!(selected.kind, ContainerRuntimeKind::PodmanRootless);

        let fallback_lima = RuntimeSelection::from((
            linux_candidates,
            vec!["/home/dev/.lima/default/sock/docker.sock".to_string()],
        ))
        .0
        .unwrap();
        assert_eq!(fallback_lima.kind, ContainerRuntimeKind::Lima);

        let win_candidates = WindowsRuntimeCandidates::from(&WindowsRuntimeEnv::default()).0;
        let win_podman = RuntimeSelection::from((
            win_candidates.clone(),
            vec!["//./PIPE/PODMAN-MACHINE-DEFAULT".to_string()],
        ))
        .0
        .unwrap();
        assert_eq!(win_podman.kind, ContainerRuntimeKind::PodmanMachine);

        let win_wsl =
            RuntimeSelection::from((win_candidates, vec!["wsl://docker.exe".to_string()]))
                .0
                .unwrap();
        assert_eq!(win_wsl.kind, ContainerRuntimeKind::Wsl2Docker);
    }

    #[test]
    fn win32_pipe_path_encodes_null_terminated_utf16_backslash_path() {
        let wide = Win32PipePath::from("//./pipe/docker_engine").0;
        assert_eq!(wide.last().copied(), Some(0));
        let decoded = String::from_utf16(&wide[..wide.len() - 1]).unwrap();
        assert_eq!(decoded, r"\\.\pipe\docker_engine");
    }
}
