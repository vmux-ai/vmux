use std::path::PathBuf;

use vmux_time::{CivilDate, CivilDateTime, Utc, WallClock};

use crate::{BUILD_PROFILE, Paths, Product, Profile, RuntimeData};

#[derive(Clone, Debug)]
pub struct ServicePaths {
    build: &'static str,
    profile: String,
}

pub struct ServiceLogPrefix(pub String);

impl From<&ServicePaths> for ServiceLogPrefix {
    fn from(paths: &ServicePaths) -> Self {
        let product = Product::runtime_stem();
        if paths.profile == "personal" {
            Self(format!("{product}-{}", paths.build))
        } else {
            Self(format!("{product}-{}-{}", paths.build, paths.profile))
        }
    }
}

struct ServiceFileName(String);

impl From<(&ServicePaths, &str)> for ServiceFileName {
    fn from((paths, extension): (&ServicePaths, &str)) -> Self {
        Self(format!("{}.{extension}", ServiceLogPrefix::from(paths).0))
    }
}

struct ServiceRuntimePath(PathBuf);

impl From<(&ServicePaths, &str)> for ServiceRuntimePath {
    fn from((paths, extension): (&ServicePaths, &str)) -> Self {
        Self(ServicePaths::dir().join(ServiceFileName::from((paths, extension)).0))
    }
}

impl From<Profile> for ServicePaths {
    fn from(profile: Profile) -> Self {
        Self {
            build: BUILD_PROFILE,
            profile: String::from(profile),
        }
    }
}

impl ServicePaths {
    pub fn current() -> Self {
        Self::from(Profile::current())
    }

    pub fn build_profile() -> &'static str {
        BUILD_PROFILE
    }

    pub fn dir() -> PathBuf {
        RuntimeData::from(&Paths::current()).0.join("services")
    }

    pub fn inspect_sockets_dir() -> PathBuf {
        Self::dir().join("inspect")
    }

    pub fn log_dir() -> PathBuf {
        RuntimeData::from(&Paths::current()).0.join("logs")
    }

    pub fn shell_integration_dir() -> PathBuf {
        Paths::current().shared_data().join("shell-integration")
    }

    pub fn socket(&self) -> PathBuf {
        ServiceRuntimePath::from((self, "sock")).0
    }

    pub fn pid(&self) -> PathBuf {
        ServiceRuntimePath::from((self, "pid")).0
    }

    pub fn daemon_lock(&self) -> PathBuf {
        ServiceRuntimePath::from((self, "lock")).0
    }

    pub fn identity(&self) -> PathBuf {
        ServiceRuntimePath::from((self, "identity")).0
    }

    pub fn log(&self) -> PathBuf {
        Self::log_dir().join(ServiceFileName::from((self, "log")).0)
    }

    pub fn current_log(&self) -> PathBuf {
        let date = CivilDate::from(CivilDateTime::from(Utc(WallClock)));
        Self::log_dir().join(format!("{}.{date}.log", ServiceLogPrefix::from(self).0))
    }
}

impl From<Option<&str>> for ServicePaths {
    fn from(profile: Option<&str>) -> Self {
        match profile.map(str::trim).filter(|value| !value.is_empty()) {
            Some(name) => Self::from(Profile::named(name)),
            None => Self::current(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct RemotePaths {
    service: ServicePaths,
}

impl From<ServicePaths> for RemotePaths {
    fn from(service: ServicePaths) -> Self {
        Self { service }
    }
}

pub struct LegacyAuthorizationsPath(pub PathBuf);

impl From<&RemotePaths> for LegacyAuthorizationsPath {
    fn from(paths: &RemotePaths) -> Self {
        Self(ServiceRuntimePath::from((&paths.service, "remote-authorizations")).0)
    }
}

impl RemotePaths {
    pub fn current() -> Self {
        Self::from(ServicePaths::current())
    }

    pub fn relay_token(&self) -> PathBuf {
        ServiceRuntimePath::from((&self.service, "remote-token")).0
    }

    pub fn authorizations(&self) -> PathBuf {
        ServiceRuntimePath::from((&self.service, "remote-authorizations.ron")).0
    }

    pub fn state(&self) -> PathBuf {
        ServiceRuntimePath::from((&self.service, "remote-state")).0
    }

    pub fn certificate(&self) -> PathBuf {
        ServiceRuntimePath::from((&self.service, "remote-cert")).0
    }

    pub fn key(&self) -> PathBuf {
        ServiceRuntimePath::from((&self.service, "remote-key")).0
    }

    pub fn fingerprint(&self) -> PathBuf {
        ServiceRuntimePath::from((&self.service, "remote-fingerprint")).0
    }

    pub fn relay_device(&self) -> PathBuf {
        ServiceRuntimePath::from((&self.service, "remote-device")).0
    }

    pub fn relay_url(&self) -> PathBuf {
        ServiceRuntimePath::from((&self.service, "remote-relay-url")).0
    }

    pub fn relay_registration(&self) -> PathBuf {
        ServiceRuntimePath::from((&self.service, "remote-relay-registration")).0
    }

    pub fn relay_assertion(&self) -> PathBuf {
        ServiceRuntimePath::from((&self.service, "remote-relay-assertion")).0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_profile_is_compile_env() {
        let profile = ServicePaths::build_profile();
        assert!(!profile.is_empty());
        assert!(matches!(profile, "release" | "local" | "dev"));
    }

    #[test]
    fn socket_path_includes_profile_suffix() {
        let socket = ServicePaths::current().socket();
        let name = socket.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("vmux-"));
        assert!(name.ends_with(".sock"));
        assert!(name.contains(ServicePaths::build_profile()));
    }

    #[test]
    fn remote_token_uses_profile_file_name() {
        let path = RemotePaths::current().relay_token();
        assert_eq!(
            path.extension().and_then(|value| value.to_str()),
            Some("remote-token")
        );
    }

    #[test]
    fn remote_assertion_uses_profile_file_name() {
        let path = RemotePaths::current().relay_assertion();
        assert_eq!(
            path.extension().and_then(|value| value.to_str()),
            Some("remote-relay-assertion")
        );
    }

    #[test]
    fn remote_authorizations_use_profile_file_name() {
        let path = RemotePaths::current().authorizations();
        assert!(
            path.file_name()
                .and_then(|value| value.to_str())
                .is_some_and(|name| name.ends_with(".remote-authorizations.ron"))
        );
        let legacy = LegacyAuthorizationsPath::from(&RemotePaths::current()).0;
        assert_eq!(
            legacy.extension().and_then(|value| value.to_str()),
            Some("remote-authorizations")
        );
    }

    #[test]
    fn profile_file_name_suffixes_only_non_personal() {
        let personal = ServicePaths {
            build: "dev",
            profile: "personal".to_string(),
        };
        let test_dev = ServicePaths {
            build: "dev",
            profile: "test".to_string(),
        };
        let test_release = ServicePaths {
            build: "release",
            profile: "test".to_string(),
        };

        assert_eq!(
            ServiceFileName::from((&personal, "sock")).0,
            "vmux-dev.sock"
        );
        assert_eq!(
            ServiceFileName::from((&test_dev, "sock")).0,
            "vmux-dev-test.sock"
        );
        assert_eq!(
            ServiceFileName::from((&test_release, "log")).0,
            "vmux-release-test.log"
        );
    }

    #[test]
    fn pid_log_identity_paths_share_profile_suffix() {
        let paths = ServicePaths::current();
        let suffix = format!("vmux-{}", ServicePaths::build_profile());
        for path in [paths.pid(), paths.identity(), paths.log()] {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            assert!(
                name.starts_with(&suffix),
                "expected {name} to start with {suffix}"
            );
        }
    }

    #[test]
    fn service_and_log_dirs_nest_under_runtime_data_dir() {
        let base = RuntimeData::from(&Paths::current()).0;
        assert_eq!(ServicePaths::dir(), base.join("services"));
        assert_eq!(ServicePaths::log_dir(), base.join("logs"));
    }

    #[test]
    fn log_path_lives_in_log_dir_not_service_dir() {
        let paths = ServicePaths::current();
        let path = paths.log();
        assert_eq!(path.parent().unwrap(), ServicePaths::log_dir());
        assert_ne!(path.parent().unwrap(), ServicePaths::dir());
        assert_eq!(
            path.file_name().unwrap().to_string_lossy(),
            ServiceFileName::from((&paths, "log")).0
        );
    }

    #[test]
    fn dated_log_files_keep_personal_and_named_profile_identity() {
        for (profile, suffix) in [("personal", ""), ("test-x", "-test-x")] {
            let paths = ServicePaths {
                build: "dev",
                profile: profile.to_string(),
            };
            let before = CivilDate::from(CivilDateTime::from(Utc(WallClock)));
            let path = paths.current_log();
            let after = CivilDate::from(CivilDateTime::from(Utc(WallClock)));
            let name = path.file_name().unwrap().to_str().unwrap();
            let prefix = format!("{}-dev{suffix}.", Product::runtime_stem());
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
        let paths = ServicePaths::from(Profile::named("work"));
        let current = paths.current_log();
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
