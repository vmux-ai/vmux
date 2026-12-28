use std::path::PathBuf;

use vmux_time::{CivilDate, CivilDateTime, Utc, WallClock};

use crate::{BUILD_PROFILE, Paths, Product, Profile};

#[derive(Clone, Debug)]
pub struct ServicePaths {
    build: &'static str,
    profile: String,
}

impl ServicePaths {
    pub fn current() -> Self {
        Self::for_profile(Profile::current())
    }

    pub fn for_profile(profile: Profile) -> Self {
        Self {
            build: BUILD_PROFILE,
            profile: String::from(profile),
        }
    }

    pub fn build_profile() -> &'static str {
        BUILD_PROFILE
    }

    pub fn dir() -> PathBuf {
        Paths::current().runtime_data().join("services")
    }

    pub fn inspect_sockets_dir() -> PathBuf {
        Self::dir().join("inspect")
    }

    pub fn log_dir() -> PathBuf {
        Paths::current().runtime_data().join("logs")
    }

    pub fn shell_integration_dir() -> PathBuf {
        Paths::current().shared_data().join("shell-integration")
    }

    pub fn socket(&self) -> PathBuf {
        self.runtime_file("sock")
    }

    pub fn pid(&self) -> PathBuf {
        self.runtime_file("pid")
    }

    pub fn daemon_lock(&self) -> PathBuf {
        self.runtime_file("lock")
    }

    pub fn identity(&self) -> PathBuf {
        self.runtime_file("identity")
    }

    pub fn log(&self) -> PathBuf {
        Self::log_dir().join(self.file_name("log"))
    }

    pub fn log_prefix(&self) -> String {
        self.stem()
    }

    pub fn current_log(&self) -> PathBuf {
        let date = CivilDate::from(CivilDateTime::from(Utc(WallClock)));
        Self::log_dir().join(format!("{}.{date}.log", self.log_prefix()))
    }

    pub fn remote(&self) -> RemotePaths {
        RemotePaths {
            service: self.clone(),
        }
    }

    fn stem(&self) -> String {
        let product = Product::runtime_stem();
        if self.profile == "personal" {
            format!("{product}-{}", self.build)
        } else {
            format!("{product}-{}-{}", self.build, self.profile)
        }
    }

    fn file_name(&self, extension: &str) -> String {
        format!("{}.{extension}", self.stem())
    }

    fn runtime_file(&self, extension: &str) -> PathBuf {
        Self::dir().join(self.file_name(extension))
    }
}

impl From<Option<&str>> for ServicePaths {
    fn from(profile: Option<&str>) -> Self {
        match profile.map(str::trim).filter(|value| !value.is_empty()) {
            Some(name) => Self::for_profile(Profile::named(name)),
            None => Self::current(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct RemotePaths {
    service: ServicePaths,
}

impl RemotePaths {
    pub fn current() -> Self {
        ServicePaths::current().remote()
    }

    pub fn relay_token(&self) -> PathBuf {
        self.service.runtime_file("remote-token")
    }

    pub fn authorizations(&self) -> PathBuf {
        self.service.runtime_file("remote-authorizations.ron")
    }

    pub fn legacy_authorizations(&self) -> PathBuf {
        self.service.runtime_file("remote-authorizations")
    }

    pub fn state(&self) -> PathBuf {
        self.service.runtime_file("remote-state")
    }

    pub fn certificate(&self) -> PathBuf {
        self.service.runtime_file("remote-cert")
    }

    pub fn key(&self) -> PathBuf {
        self.service.runtime_file("remote-key")
    }

    pub fn fingerprint(&self) -> PathBuf {
        self.service.runtime_file("remote-fingerprint")
    }

    pub fn relay_device(&self) -> PathBuf {
        self.service.runtime_file("remote-device")
    }

    pub fn relay_url(&self) -> PathBuf {
        self.service.runtime_file("remote-relay-url")
    }

    pub fn relay_registration(&self) -> PathBuf {
        self.service.runtime_file("remote-relay-registration")
    }

    pub fn relay_assertion(&self) -> PathBuf {
        self.service.runtime_file("remote-relay-assertion")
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
        let legacy = RemotePaths::current().legacy_authorizations();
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

        assert_eq!(personal.file_name("sock"), "vmux-dev.sock");
        assert_eq!(test_dev.file_name("sock"), "vmux-dev-test.sock");
        assert_eq!(test_release.file_name("log"), "vmux-release-test.log");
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
        let base = Paths::current().runtime_data();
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
            paths.file_name("log")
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
        let paths = ServicePaths::for_profile(Profile::named("work"));
        let current = paths.current_log();
        let name = current.file_name().unwrap().to_str().unwrap();
        let expected_prefix = format!("{}.", paths.log_prefix());
        assert!(
            name.starts_with(&expected_prefix) && name.ends_with(".log"),
            "log_prefix {} did not match current_log {name}",
            paths.log_prefix()
        );
        assert!(paths.log_prefix().ends_with("-work"));
    }
}
