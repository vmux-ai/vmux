use std::path::PathBuf;

use vmux_time::{CivilDate, CivilDateTime, Utc, WallClock};

use crate::{BUILD_PROFILE, Paths, Product, Profile, RuntimeData};

#[derive(Clone, Debug)]
pub struct ServicePaths {
    pub build: &'static str,
    pub profile: String,
    pub dir: PathBuf,
    pub log_dir: PathBuf,
    pub socket: PathBuf,
    pub pid: PathBuf,
    pub daemon_lock: PathBuf,
    pub identity: PathBuf,
    pub log: PathBuf,
}

pub struct ServiceLogPrefix(pub String);

impl From<(&'static str, &str)> for ServiceLogPrefix {
    fn from((build, profile): (&'static str, &str)) -> Self {
        let product = Product::RUNTIME_STEM;
        if profile == "personal" {
            Self(format!("{product}-{build}"))
        } else {
            Self(format!("{product}-{build}-{profile}"))
        }
    }
}

impl From<&ServicePaths> for ServiceLogPrefix {
    fn from(paths: &ServicePaths) -> Self {
        Self::from((paths.build, paths.profile.as_str()))
    }
}

struct ServiceFileName(String);

impl From<(&'static str, &str, &str)> for ServiceFileName {
    fn from((build, profile, extension): (&'static str, &str, &str)) -> Self {
        Self(format!(
            "{}.{extension}",
            ServiceLogPrefix::from((build, profile)).0
        ))
    }
}

impl From<(&ServicePaths, &str)> for ServiceFileName {
    fn from((paths, extension): (&ServicePaths, &str)) -> Self {
        Self::from((paths.build, paths.profile.as_str(), extension))
    }
}

impl From<Profile> for ServicePaths {
    fn from(profile: Profile) -> Self {
        let profile = String::from(profile);
        let runtime = RuntimeData::from(&Paths::from(())).0;
        let dir = runtime.join("services");
        let log_dir = runtime.join("logs");
        let socket = dir.join(ServiceFileName::from((BUILD_PROFILE, profile.as_str(), "sock")).0);
        let pid = dir.join(ServiceFileName::from((BUILD_PROFILE, profile.as_str(), "pid")).0);
        let daemon_lock =
            dir.join(ServiceFileName::from((BUILD_PROFILE, profile.as_str(), "lock")).0);
        let identity =
            dir.join(ServiceFileName::from((BUILD_PROFILE, profile.as_str(), "identity")).0);
        let log = log_dir.join(ServiceFileName::from((BUILD_PROFILE, profile.as_str(), "log")).0);
        Self {
            build: BUILD_PROFILE,
            profile,
            dir,
            log_dir,
            socket,
            pid,
            daemon_lock,
            identity,
            log,
        }
    }
}

impl From<()> for ServicePaths {
    fn from((): ()) -> Self {
        Self::from(Profile::from(()))
    }
}

impl From<Option<&str>> for ServicePaths {
    fn from(profile: Option<&str>) -> Self {
        match profile.map(str::trim).filter(|value| !value.is_empty()) {
            Some(name) => Self::from(Profile::from(name)),
            None => Self::from(()),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CurrentServiceLog<'a>(pub &'a ServicePaths);

impl From<CurrentServiceLog<'_>> for PathBuf {
    fn from(CurrentServiceLog(paths): CurrentServiceLog<'_>) -> Self {
        let date = CivilDate::from(CivilDateTime::from(Utc(WallClock)));
        paths
            .log_dir
            .join(format!("{}.{date}.log", ServiceLogPrefix::from(paths).0))
    }
}

#[derive(Clone, Debug)]
pub struct RemotePaths {
    pub legacy_authorizations: PathBuf,
    pub relay_token: PathBuf,
    pub authorizations: PathBuf,
    pub state: PathBuf,
    pub certificate: PathBuf,
    pub key: PathBuf,
    pub fingerprint: PathBuf,
    pub relay_device: PathBuf,
    pub relay_url: PathBuf,
    pub relay_registration: PathBuf,
    pub relay_assertion: PathBuf,
}

impl Default for RemotePaths {
    fn default() -> Self {
        Self::from(ServicePaths::from(()))
    }
}

impl From<ServicePaths> for RemotePaths {
    fn from(service: ServicePaths) -> Self {
        Self {
            legacy_authorizations: service
                .dir
                .join(ServiceFileName::from((&service, "remote-authorizations")).0),
            relay_token: service
                .dir
                .join(ServiceFileName::from((&service, "remote-token")).0),
            authorizations: service
                .dir
                .join(ServiceFileName::from((&service, "remote-authorizations.ron")).0),
            state: service
                .dir
                .join(ServiceFileName::from((&service, "remote-state")).0),
            certificate: service
                .dir
                .join(ServiceFileName::from((&service, "remote-cert")).0),
            key: service
                .dir
                .join(ServiceFileName::from((&service, "remote-key")).0),
            fingerprint: service
                .dir
                .join(ServiceFileName::from((&service, "remote-fingerprint")).0),
            relay_device: service
                .dir
                .join(ServiceFileName::from((&service, "remote-device")).0),
            relay_url: service
                .dir
                .join(ServiceFileName::from((&service, "remote-relay-url")).0),
            relay_registration: service
                .dir
                .join(ServiceFileName::from((&service, "remote-relay-registration")).0),
            relay_assertion: service
                .dir
                .join(ServiceFileName::from((&service, "remote-relay-assertion")).0),
        }
    }
}

pub struct LegacyAuthorizationsPath(pub PathBuf);

impl From<&RemotePaths> for LegacyAuthorizationsPath {
    fn from(paths: &RemotePaths) -> Self {
        Self(paths.legacy_authorizations.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_profile_is_compile_env() {
        let profile = BUILD_PROFILE;
        assert!(!profile.is_empty());
        assert!(matches!(profile, "release" | "local" | "dev"));
    }

    #[test]
    fn socket_path_includes_profile_suffix() {
        let socket = ServicePaths::from(()).socket;
        let name = socket.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("vmux-"));
        assert!(name.ends_with(".sock"));
        assert!(name.contains(BUILD_PROFILE));
    }

    #[test]
    fn remote_token_uses_profile_file_name() {
        let path = RemotePaths::default().relay_token;
        assert_eq!(
            path.extension().and_then(|value| value.to_str()),
            Some("remote-token")
        );
    }

    #[test]
    fn remote_assertion_uses_profile_file_name() {
        let path = RemotePaths::default().relay_assertion;
        assert_eq!(
            path.extension().and_then(|value| value.to_str()),
            Some("remote-relay-assertion")
        );
    }

    #[test]
    fn remote_authorizations_use_profile_file_name() {
        let path = RemotePaths::default().authorizations;
        assert!(
            path.file_name()
                .and_then(|value| value.to_str())
                .is_some_and(|name| name.ends_with(".remote-authorizations.ron"))
        );
        let legacy = LegacyAuthorizationsPath::from(&RemotePaths::default()).0;
        assert_eq!(
            legacy.extension().and_then(|value| value.to_str()),
            Some("remote-authorizations")
        );
    }

    #[test]
    fn profile_file_name_suffixes_only_non_personal() {
        assert_eq!(
            ServiceFileName::from(("dev", "personal", "sock")).0,
            "vmux-dev.sock"
        );
        assert_eq!(
            ServiceFileName::from(("dev", "test", "sock")).0,
            "vmux-dev-test.sock"
        );
        assert_eq!(
            ServiceFileName::from(("release", "test", "log")).0,
            "vmux-release-test.log"
        );
    }

    #[test]
    fn pid_log_identity_paths_share_profile_suffix() {
        let paths = ServicePaths::from(());
        let suffix = format!("vmux-{BUILD_PROFILE}");
        for path in [&paths.pid, &paths.identity, &paths.log] {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            assert!(
                name.starts_with(&suffix),
                "expected {name} to start with {suffix}"
            );
        }
    }

    #[test]
    fn service_and_log_dirs_nest_under_runtime_data_dir() {
        let base = RuntimeData::from(&Paths::from(())).0;
        let service = ServicePaths::from(());
        assert_eq!(service.dir, base.join("services"));
        assert_eq!(service.log_dir, base.join("logs"));
    }

    #[test]
    fn log_path_lives_in_log_dir_not_service_dir() {
        let paths = ServicePaths::from(());
        assert_eq!(paths.log.parent().unwrap(), paths.log_dir);
        assert_ne!(paths.log.parent().unwrap(), paths.dir);
        assert_eq!(
            paths.log.file_name().unwrap().to_string_lossy(),
            ServiceFileName::from((&paths, "log")).0
        );
    }

    #[test]
    fn dated_log_files_keep_personal_and_named_profile_identity() {
        for (profile, suffix) in [("personal", ""), ("test-x", "-test-x")] {
            let mut paths = ServicePaths::from(Profile::from(profile));
            paths.build = "dev";
            let before = CivilDate::from(CivilDateTime::from(Utc(WallClock)));
            let path = PathBuf::from(CurrentServiceLog(&paths));
            let after = CivilDate::from(CivilDateTime::from(Utc(WallClock)));
            let name = path.file_name().unwrap().to_str().unwrap();
            let prefix = format!("{}-dev{suffix}.", Product::RUNTIME_STEM);
            let date = name
                .strip_prefix(&prefix)
                .unwrap()
                .strip_suffix(".log")
                .unwrap();
            let date: CivilDate = date.parse().unwrap();
            assert!(date == before || date == after, "got {name}");
            assert!(
                path.parent().unwrap().ends_with("logs"),
                "got {}",
                path.display()
            );
        }
    }

    #[test]
    fn named_profile_log_prefix_matches_current_log() {
        let paths = ServicePaths::from(Profile::from("work"));
        let current = PathBuf::from(CurrentServiceLog(&paths));
        let name = current.file_name().unwrap().to_str().unwrap();
        let log_prefix = ServiceLogPrefix::from(&paths).0;
        let expected_prefix = format!("{log_prefix}.");
        assert!(
            name.starts_with(&expected_prefix) && name.ends_with(".log"),
            "log_prefix {log_prefix} did not match current_log {name}",
        );
        assert!(log_prefix.ends_with("-work"));
    }
}
