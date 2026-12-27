use std::fmt;
use std::path::{Path, PathBuf};

pub use credentials::{CredentialStore, CredentialStoreError};
#[cfg(feature = "ecs")]
pub use ecs::{
    ActiveProfile, ActiveProfileQuery, BootstrapSpec, Directories, McpCredentials,
    MigrationComplete, MigrationRefusal, MigrationSpec, ProfileBootstrapSpec, ProfileDirectories,
    ProfileMigrationComplete, ProfileMigrationSpec, ProfilePlugin, ProfileSwitchRequested,
    ProjectsRoot, ProjectsRootError, ProjectsRootFailure, ProjectsRootFilter, ProjectsRootQuery,
    SwitchRequested,
};
pub use lease::DataLease;
pub use linux_layout::LinuxProfileLayout;
pub use product::Product;
pub use relocation::{DirectoryChild, EntryObservation, NativeRelocation};
pub use remote_app::RemoteAppPaths;
pub use service::{RemotePaths, ServicePaths};
#[cfg(feature = "logging")]
pub use storage::logging;
pub use storage::service::ServiceRuntimeFiles;
pub use storage::{
    ProfileStorage, STORAGE_CATALOG, StorageEntry, StorageFormat, StorageScope,
    VAULT_IGNORED_ROOTS, VAULT_IGNORED_SUFFIXES, VaultSyncPolicy,
};
pub use windows_layout::{RelocationError, RelocationSpec, WindowsProfileLayout};

pub mod account_credentials;
mod credentials;
pub mod driver {
    #[cfg(feature = "logging")]
    pub use crate::storage::logging;
    pub use crate::storage::service;
}
#[cfg(feature = "ecs")]
pub mod ecs;
mod isolation;
mod lease;
mod linux_layout;
pub mod linux_secrets;
pub mod mcp_credentials;
mod override_paths;
mod platform;
mod product;
mod relocation;
mod remote_app;
pub mod safe_storage;
mod service;
pub mod storage;
mod windows_layout;

pub const BUILD_PROFILE: &str = env!("VMUX_BUILD_PROFILE");

pub const GIT_HASH: &str = env!("VMUX_GIT_HASH");

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Profile {
    id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileEnvironment {
    pub test: bool,
    pub profile_raw: Option<String>,
    pub data_dir: Option<PathBuf>,
    pub demo_agent_auth: bool,
    pub cargo_test_env: bool,
    pub remote_debug_port: Option<String>,
    pub load_extensions: Option<String>,
}

impl ProfileEnvironment {
    pub fn current() -> Self {
        let mut env = Self::default();
        for (key, value) in std::env::vars_os() {
            if key == "VMUX_TEST" {
                env.test = matches!(value.to_str(), Some("1") | Some("true") | Some("yes"));
            } else if key == "VMUX_PROFILE" {
                if let Ok(raw) = value.into_string() {
                    env.profile_raw = Some(raw);
                }
            } else if key == "VMUX_DATA_DIR" && !value.is_empty() {
                env.data_dir = Some(PathBuf::from(value));
            } else if key == "VMUX_DEMO_AGENT_AUTH" {
                env.demo_agent_auth = value == "1";
            } else if (key == "CARGO_MANIFEST_DIR" || key == "NEXTEST_RUN_ID") && !value.is_empty()
            {
                env.cargo_test_env = true;
            } else if key == "VMUX_REMOTE_DEBUG_PORT" {
                if let Ok(raw) = value.into_string()
                    && !raw.is_empty()
                {
                    env.remote_debug_port = Some(raw);
                }
            } else if key == "VMUX_LOAD_EXTENSIONS"
                && let Ok(raw) = value.into_string()
                && !raw.is_empty()
            {
                env.load_extensions = Some(raw);
            }
        }
        env
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionEnvironment {
    pub test: bool,
    pub profile: Profile,
    pub data_dir_override: bool,
}

impl SessionEnvironment {
    pub fn current() -> Self {
        let env = ProfileEnvironment::current();
        Self {
            test: env.test,
            profile: Profile::named(env.profile_raw.as_deref().unwrap_or_default()),
            data_dir_override: env.data_dir.is_some(),
        }
    }

    pub fn requires_inherited_service_environment() -> bool {
        let current = Self::current();
        current.test || current.profile.id() != "personal" || current.data_dir_override
    }

    pub fn is_test() -> bool {
        ProfileEnvironment::current().test
    }
}

impl Profile {
    pub fn current() -> Self {
        Self::named(
            ProfileEnvironment::current()
                .profile_raw
                .as_deref()
                .unwrap_or_default(),
        )
    }

    pub fn named(raw: &str) -> Self {
        let cleaned: String = raw
            .trim()
            .to_ascii_lowercase()
            .chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
                    character
                } else {
                    '-'
                }
            })
            .collect();
        let id = cleaned.trim_matches('-');
        Self {
            id: if id.is_empty() {
                "personal".to_string()
            } else {
                id.to_string()
            },
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn cef_keychain_switches(&self) -> &'static [&'static str] {
        Self::cef_keychain_switches_for(SessionEnvironment::is_test())
    }

    fn cef_keychain_switches_for(is_test_session: bool) -> &'static [&'static str] {
        if is_test_session {
            &["use-mock-keychain"]
        } else {
            &[]
        }
    }
}

impl fmt::Display for Profile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.id)
    }
}

impl AsRef<str> for Profile {
    fn as_ref(&self) -> &str {
        &self.id
    }
}

impl From<Profile> for String {
    fn from(profile: Profile) -> Self {
        profile.id
    }
}

#[derive(Clone, Debug)]
pub struct ProfilePaths {
    build: &'static str,
    profile: Profile,
    data: PathBuf,
    config: PathBuf,
    home: PathBuf,
    store_override: Option<PathBuf>,
    test: bool,
}

#[derive(Debug)]
pub enum ProjectsDirectoryError {
    Create(std::io::Error),
    Resolve(std::io::Error),
}

impl fmt::Display for ProjectsDirectoryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Create(error) => {
                write!(formatter, "failed to create projects directory: {error}")
            }
            Self::Resolve(error) => {
                write!(formatter, "failed to resolve projects directory: {error}")
            }
        }
    }
}

impl std::error::Error for ProjectsDirectoryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Create(error) | Self::Resolve(error) => Some(error),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectsDirectory(PathBuf);

impl ProjectsDirectory {
    pub fn ensure() -> Result<Self, ProjectsDirectoryError> {
        Self::ensure_at(ProfilePaths::current().projects())
    }

    pub fn ensure_at(path: PathBuf) -> Result<Self, ProjectsDirectoryError> {
        storage::fs::ProfileFs::ensure_projects_dir(path).map(Self)
    }

    pub fn contains(&self, path: &Path) -> bool {
        path.starts_with(&self.0)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl From<ProjectsDirectory> for PathBuf {
    fn from(dir: ProjectsDirectory) -> Self {
        dir.0
    }
}

pub(crate) struct PlatformDataBase(pub(crate) PathBuf);

impl PlatformDataBase {
    pub(crate) fn resolve(self) -> PathBuf {
        <platform::Platform as platform::ProfilePlatform>::data_base(self.0)
    }
}

impl ProfilePaths {
    pub fn at(profile: Profile, data: PathBuf) -> Self {
        assert!(data.is_absolute(), "profile data root must be absolute");
        let (config, home) =
            Self::native_paths(&data, ProfileEnvironment::current().data_dir.is_some());
        Self {
            build: BUILD_PROFILE,
            profile,
            data,
            config,
            home,
            store_override: None,
            test: false,
        }
    }

    pub(crate) fn native_paths(data: &Path, isolated: bool) -> (PathBuf, PathBuf) {
        if isolated {
            return (data.join("config"), data.join("home"));
        }
        let home = <platform::Platform as platform::ProfilePlatform>::native_home();
        (home.join(Product::config_name()), home)
    }

    pub fn shared_data(&self) -> PathBuf {
        self.data.clone()
    }

    pub fn runtime_data(&self) -> PathBuf {
        Self::runtime_data_for(&self.data, self.build)
    }

    pub fn runtime_data_for(shared_data: &Path, build: &str) -> PathBuf {
        if matches!(build, "release" | "local") {
            shared_data.to_path_buf()
        } else {
            shared_data.join(build)
        }
    }

    pub fn application_data(&self) -> PathBuf {
        self.data.clone()
    }

    pub fn config(&self) -> PathBuf {
        self.config.clone()
    }

    pub fn home(&self) -> PathBuf {
        self.home.clone()
    }

    pub fn projects(&self) -> PathBuf {
        self.config().join("projects")
    }

    pub fn recording(&self) -> PathBuf {
        Self::recording_dir_for(&self.shared_data(), self.profile.id())
    }

    pub fn settings_candidates(&self) -> Vec<PathBuf> {
        Self::settings_candidates_in(&self.config(), Self::config_suffix())
    }

    pub fn settings(&self) -> PathBuf {
        let candidates = self.settings_candidates();
        candidates
            .iter()
            .find(|path| path.exists())
            .or_else(|| candidates.last())
            .cloned()
            .expect("settings candidates always include the shared path")
    }

    pub fn profile(&self) -> PathBuf {
        self.shared_data().join("profiles").join(self.profile.id())
    }

    pub fn session(&self) -> PathBuf {
        self.profile().join("session.ron")
    }

    pub fn store(&self) -> PathBuf {
        let dir = self.store_override.as_deref().unwrap_or(&self.data);
        storage::fs::ProfileFs::ensure_dir_all(dir);
        dir.to_path_buf()
    }

    pub fn agents(&self) -> PathBuf {
        self.data.join("agents")
    }

    pub fn extensions(&self) -> PathBuf {
        self.data.join("extensions")
    }

    pub fn lsp(&self) -> PathBuf {
        self.data.join("lsp")
    }

    fn recording_dir_for(data: &Path, profile: &str) -> PathBuf {
        data.join("profiles").join(profile).join("recording")
    }

    fn config_suffix() -> Option<&'static str> {
        match BUILD_PROFILE {
            "release" | "local" => None,
            other => Some(other),
        }
    }

    fn settings_candidates_in(base: &Path, suffix: Option<&str>) -> Vec<PathBuf> {
        let mut candidates = Vec::new();
        if let Some(suffix) = suffix {
            candidates.push(base.join(suffix).join("settings.ron"));
        }
        candidates.push(base.join("settings.ron"));
        candidates
    }

    #[cfg(test)]
    fn store_dir_for(base: &Path, _profile: &str) -> PathBuf {
        base.to_path_buf()
    }

    #[cfg(test)]
    fn spaces_root_for(data: &Path, _profile: &str) -> PathBuf {
        data.join("spaces")
    }

    #[cfg(test)]
    fn space_dir_path(data: &Path, profile: &str, space_id: &str) -> PathBuf {
        Self::spaces_root_for(data, profile).join(space_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolated_settings_resolve_only_inside_the_fixture_directory() {
        let fixture = tempfile::tempdir().unwrap();
        let (config_dir, home_dir) = ProfilePaths::native_paths(fixture.path(), true);
        let paths = ProfilePaths {
            build: "dev",
            profile: Profile::named("onboarding"),
            data: fixture.path().to_path_buf(),
            config: config_dir,
            home: home_dir,
            store_override: None,
            test: true,
        };
        let config = fixture.path().join("config");
        std::fs::create_dir_all(&config).unwrap();
        let settings = config.join("settings.ron");
        std::fs::write(&settings, "(appearance: (locale: \"ja\"))").unwrap();
        assert_eq!(paths.settings(), settings);
        let configured = PathBuf::from("/real-user/.codex");
        let agent = paths.agent_config_directory(Some(configured.clone()), ".codex");
        assert!(agent.starts_with(fixture.path()));
        assert_ne!(agent, configured);
        for path in [
            paths.projects(),
            paths.agents(),
            paths.lsp(),
            paths.tool_home(),
            paths.profile(),
        ] {
            assert!(path.starts_with(fixture.path()), "{path:?}");
        }
    }

    #[test]
    fn recording_dir_is_nested_under_profile() {
        assert_eq!(
            ProfilePaths::recording_dir_for(Path::new("/data/Vmux"), "personal"),
            PathBuf::from("/data/Vmux/profiles/personal/recording")
        );
    }

    #[test]
    fn recording_dir_test_profile_is_nested() {
        assert_eq!(
            ProfilePaths::recording_dir_for(Path::new("/data/Vmux"), "test"),
            PathBuf::from("/data/Vmux/profiles/test/recording")
        );
    }

    #[test]
    fn sanitize_profile_keeps_safe_and_defaults_empty() {
        assert_eq!(Profile::named("test").id(), "test");
        assert_eq!(Profile::named("Test").id(), "test");
        assert_eq!(Profile::named("").id(), "personal");
        assert_eq!(Profile::named("  ").id(), "personal");
        assert_eq!(Profile::named("a/b").id(), "a-b");
        assert_eq!(Profile::named("../evil").id(), "evil");
    }

    #[test]
    fn store_dir_is_profile_agnostic_base() {
        let base = Path::new("/data/Vmux/dev");
        assert_eq!(
            ProfilePaths::store_dir_for(base, "personal"),
            PathBuf::from("/data/Vmux/dev")
        );
        assert_eq!(
            ProfilePaths::store_dir_for(base, "gregor"),
            PathBuf::from("/data/Vmux/dev")
        );
    }

    #[test]
    fn session_environment_reads_env() {
        let prev = std::env::var("VMUX_TEST").ok();
        unsafe { std::env::set_var("VMUX_TEST", "1") };
        assert!(SessionEnvironment::is_test());
        unsafe { std::env::remove_var("VMUX_TEST") };
        assert!(!SessionEnvironment::is_test());
        if let Some(p) = prev {
            unsafe { std::env::set_var("VMUX_TEST", p) };
        }
    }

    #[test]
    fn spaces_root_is_profile_agnostic() {
        let data = Path::new("/data/Vmux");
        assert_eq!(
            ProfilePaths::spaces_root_for(data, "personal"),
            PathBuf::from("/data/Vmux/spaces")
        );
        assert_eq!(
            ProfilePaths::spaces_root_for(data, "gregor"),
            PathBuf::from("/data/Vmux/spaces")
        );
    }

    #[test]
    fn active_profile_name_reads_and_sanitizes_env() {
        let prev = std::env::var("VMUX_PROFILE").ok();
        unsafe { std::env::set_var("VMUX_PROFILE", "Test/X") };
        assert_eq!(Profile::current().id(), "test-x");
        unsafe { std::env::remove_var("VMUX_PROFILE") };
        assert_eq!(Profile::current().id(), "personal");
        if let Some(p) = prev {
            unsafe { std::env::set_var("VMUX_PROFILE", p) };
        }
    }

    #[test]
    fn local_and_dev_reuse_browser_cookies_without_mixing_named_profiles() {
        let directory = tempfile::tempdir().unwrap();
        let mut local =
            ProfilePaths::at(Profile::named("personal"), directory.path().to_path_buf());
        local.build = "local";
        let mut dev = local.clone();
        dev.build = "dev";
        std::fs::create_dir_all(local.cef_directory()).unwrap();
        std::fs::write(local.cef_directory().join("Cookies"), b"persisted session").unwrap();
        assert_eq!(
            std::fs::read(dev.cef_directory().join("Cookies")).unwrap(),
            b"persisted session"
        );
        dev.profile = Profile::named("work");
        assert!(!dev.cef_directory().join("Cookies").exists());
    }

    #[test]
    fn browser_profile_adopts_legacy_local_data_once_without_overwriting_it() {
        let directory = tempfile::tempdir().unwrap();
        let mut paths =
            ProfilePaths::at(Profile::named("personal"), directory.path().to_path_buf());
        paths.build = "dev";
        let legacy = paths.profile().join("cef/local-worktree-a");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("Cookies"), b"existing login").unwrap();
        paths.prepare_browser_profile().unwrap();
        assert_eq!(
            std::fs::read(paths.cef_directory().join("Cookies")).unwrap(),
            b"existing login"
        );
        let other = paths.profile().join("cef/local-worktree-b");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("Cookies"), b"other login").unwrap();
        paths.prepare_browser_profile().unwrap();
        assert_eq!(
            std::fs::read(paths.cef_directory().join("Cookies")).unwrap(),
            b"existing login"
        );
        assert_eq!(
            std::fs::read(legacy.join("Cookies")).unwrap(),
            b"existing login"
        );
        assert_eq!(
            std::fs::read(other.join("Cookies")).unwrap(),
            b"other login"
        );
    }

    #[cfg(unix)]
    #[test]
    fn copied_browser_profile_cannot_link_back_to_live_data() {
        let live = tempfile::tempdir().unwrap();
        let copy = tempfile::tempdir().unwrap();
        let mut paths = ProfilePaths::at(Profile::named("personal"), copy.path().to_path_buf());
        paths.build = "dev";
        std::fs::write(live.path().join("Cookies"), b"live login").unwrap();
        std::fs::create_dir_all(paths.profile().join("cef")).unwrap();
        std::os::unix::fs::symlink(live.path(), paths.cef_directory()).unwrap();
        let error = paths.prepare_browser_profile().unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(
            std::fs::read(live.path().join("Cookies")).unwrap(),
            b"live login"
        );
    }

    #[cfg(unix)]
    #[test]
    fn dangling_browser_profile_link_recovers_without_blocking_startup() {
        let directory = tempfile::tempdir().unwrap();
        let mut paths =
            ProfilePaths::at(Profile::named("personal"), directory.path().to_path_buf());
        paths.build = "dev";
        std::fs::create_dir_all(paths.profile().join("cef")).unwrap();
        std::os::unix::fs::symlink("local-removed", paths.cef_directory()).unwrap();
        paths.prepare_browser_profile().unwrap();
        assert!(paths.cef_directory().symlink_metadata().is_err());
        std::fs::create_dir_all(paths.profile().join("cef/local-existing")).unwrap();
        std::os::unix::fs::symlink("local-removed", paths.cef_directory()).unwrap();
        paths.prepare_browser_profile().unwrap();
        assert!(paths.cef_directory().is_dir());
        assert_eq!(
            std::fs::read_link(paths.cef_directory()).unwrap(),
            PathBuf::from("local-existing")
        );
    }

    #[test]
    fn copied_store_and_runtime_are_separate_from_normal_data() {
        let directory = tempfile::tempdir().unwrap();
        let mut local =
            ProfilePaths::at(Profile::named("personal"), directory.path().join("normal"));
        local.build = "local";
        let mut dev = local.clone();
        dev.build = "dev";
        std::fs::write(local.store().join("store.ron"), b"workspace").unwrap();
        assert_eq!(
            std::fs::read(dev.store().join("store.ron")).unwrap(),
            b"workspace"
        );
        assert_ne!(local.runtime_data(), dev.runtime_data());
        dev = ProfilePaths::at(Profile::named("personal"), directory.path().join("copy"));
        dev.build = "dev";
        assert!(!dev.store().join("store.ron").exists());
        assert!(dev.runtime_data().starts_with(&dev.data));
    }

    #[test]
    fn test_sessions_use_mock_keychain() {
        assert_eq!(
            Profile::cef_keychain_switches_for(true),
            ["use-mock-keychain"].as_slice()
        );
    }

    #[test]
    fn interactive_sessions_use_real_keychain() {
        assert!(Profile::cef_keychain_switches_for(false).is_empty());
    }

    #[test]
    fn space_dir_is_under_vmux_spaces() {
        assert_eq!(
            ProfilePaths::space_dir_path(Path::new("/data/Vmux"), "personal", "work"),
            PathBuf::from("/data/Vmux/spaces/work")
        );
    }

    #[test]
    fn settings_live_in_dot_vmux_not_data_dir() {
        let directory = tempfile::tempdir().unwrap();
        for isolated in [false, true] {
            let data = directory
                .path()
                .join(if isolated { "copied" } else { "native" });
            let (config, home) = ProfilePaths::native_paths(&data, isolated);
            let paths = ProfilePaths {
                build: "dev",
                profile: Profile::named("personal"),
                data,
                config,
                home,
                store_override: None,
                test: false,
            };
            for candidate in paths.settings_candidates() {
                assert!(candidate.starts_with(paths.config()));
                if isolated {
                    assert!(candidate.starts_with(paths.shared_data().join("config")));
                } else {
                    assert!(!candidate.starts_with(paths.shared_data()));
                }
            }
        }
    }

    #[test]
    fn settings_candidates_prefer_per_build_override_then_shared() {
        let base = PathBuf::from("/base");
        assert_eq!(
            ProfilePaths::settings_candidates_in(&base, None),
            vec![base.join("settings.ron")]
        );
        assert_eq!(
            ProfilePaths::settings_candidates_in(&base, Some("dev")),
            vec![
                base.join("dev").join("settings.ron"),
                base.join("settings.ron"),
            ]
        );
    }
}
