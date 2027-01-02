use std::error::Error;
use std::path::{Path, PathBuf};
use std::{env, fmt, io};

pub use credentials::{CredentialStore, CredentialStoreError, CredentialValue, CredentialWritten};
#[cfg(feature = "ecs")]
pub use ecs::{
    ActiveProfile, ActiveProfileQuery, BootstrapSpec, Directories, McpCredentials,
    MigrationComplete, MigrationRefusal, MigrationSpec, ProfileBootstrapSpec, ProfileDirectories,
    ProfileMigrationComplete, ProfileMigrationSpec, ProfilePlugin, ProfileSwitchRequested,
    ProjectsRoot, ProjectsRootError, ProjectsRootFailure, ProjectsRootFilter, ProjectsRootQuery,
    SwitchRequested,
};
pub use isolation::{AgentConfigDirectory, AgentHomeIsolated, PathsIsolated, ToolHome};
pub use lease::{ActiveLeaseBuild, DaemonLease, DataLease, DesktopLease, RuntimeActivated};
pub use linux_layout::LinuxProfileLayout;
pub use product::Product;
pub use relocation::{DirectoryChild, EntryObservation, NativeRelocation};
pub use remote_app::RemoteAppPaths;
pub use service::{
    CurrentServiceLog, LegacyAuthorizationsPath, RemotePaths, ServiceLogPrefix, ServicePaths,
};
#[cfg(feature = "logging")]
pub use storage::logging;
pub use storage::service::ServiceRuntimeFiles;
pub use storage::{
    AgentApprovalsFile, ContainerSettingsFile, STORAGE_CATALOG, Storage, StorageEntry,
    StorageFormat, StorageScope, VAULT_IGNORED_ROOTS, VAULT_IGNORED_SUFFIXES, VaultSyncPolicy,
};
pub use windows_layout::{RelocationError, RelocationSpec, WindowsProfileLayout};

use storage::fs::{EnsuredDir, EnsuredProjectsDir};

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
    pub id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Environment {
    pub test: bool,
    pub profile_raw: Option<String>,
    pub data_dir: Option<PathBuf>,
    pub demo_agent_auth: bool,
    pub cargo_test_env: bool,
    pub remote_debug_port: Option<String>,
    pub load_extensions: Option<String>,
}

impl From<()> for Environment {
    fn from((): ()) -> Self {
        let mut env = Self::default();
        for (key, value) in env::vars_os() {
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

impl From<Environment> for SessionEnvironment {
    fn from(env: Environment) -> Self {
        Self {
            test: env.test,
            profile: Profile::from(env.profile_raw.as_deref().unwrap_or_default()),
            data_dir_override: env.data_dir.is_some(),
        }
    }
}

impl From<()> for SessionEnvironment {
    fn from((): ()) -> Self {
        Self::from(Environment::from(()))
    }
}

pub struct InheritedServiceEnvironment(pub bool);

impl From<()> for InheritedServiceEnvironment {
    fn from((): ()) -> Self {
        let current = SessionEnvironment::from(());
        Self(current.test || current.profile.id != "personal" || current.data_dir_override)
    }
}

#[derive(Clone, Copy)]
struct CefKeychainSwitches(&'static [&'static str]);

impl From<bool> for CefKeychainSwitches {
    fn from(is_test_session: bool) -> Self {
        if is_test_session {
            Self(&["use-mock-keychain"])
        } else {
            Self(&[])
        }
    }
}

impl From<()> for Profile {
    fn from((): ()) -> Self {
        Self::from(
            Environment::from(())
                .profile_raw
                .as_deref()
                .unwrap_or_default(),
        )
    }
}

impl From<&str> for Profile {
    fn from(raw: &str) -> Self {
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
}

impl From<&String> for Profile {
    fn from(raw: &String) -> Self {
        Self::from(raw.as_str())
    }
}

impl From<&Profile> for &'static [&'static str] {
    fn from(_profile: &Profile) -> Self {
        CefKeychainSwitches::from(SessionEnvironment::from(()).test).0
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
pub struct Paths {
    pub build: &'static str,
    pub profile: Profile,
    pub data: PathBuf,
    pub config: PathBuf,
    pub home: PathBuf,
    pub store_override: Option<PathBuf>,
    pub test: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Isolated;

#[derive(Debug)]
pub enum ProjectsDirectoryError {
    Create(io::Error),
    Resolve(io::Error),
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

impl Error for ProjectsDirectoryError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Create(error) | Self::Resolve(error) => Some(error),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectsDirectory(pub PathBuf);

impl TryFrom<PathBuf> for ProjectsDirectory {
    type Error = ProjectsDirectoryError;

    fn try_from(path: PathBuf) -> Result<Self, Self::Error> {
        EnsuredProjectsDir::try_from(path).map(|dir| Self(dir.0))
    }
}

impl AsRef<Path> for ProjectsDirectory {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl From<ProjectsDirectory> for PathBuf {
    fn from(dir: ProjectsDirectory) -> Self {
        dir.0
    }
}

pub(crate) struct PlatformDataBase(pub(crate) PathBuf);

impl From<PlatformDataBase> for PathBuf {
    fn from(base: PlatformDataBase) -> Self {
        Self::from(platform::DataBase(base.0.as_path()))
    }
}

pub(crate) struct NativePaths {
    pub(crate) config: PathBuf,
    pub(crate) home: PathBuf,
}

impl From<(&Path, bool)> for NativePaths {
    fn from((data, isolated): (&Path, bool)) -> Self {
        if isolated {
            return Self {
                config: data.join("config"),
                home: data.join("home"),
            };
        }
        let home = platform::NativeHome::from(()).0;
        Self {
            config: home.join(Product::CONFIG_NAME),
            home,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeData(pub PathBuf);

impl From<(&Path, &str)> for RuntimeData {
    fn from((shared_data, build): (&Path, &str)) -> Self {
        if matches!(build, "release" | "local") {
            Self(shared_data.to_path_buf())
        } else {
            Self(shared_data.join(build))
        }
    }
}

impl From<&Paths> for RuntimeData {
    fn from(paths: &Paths) -> Self {
        Self::from((paths.data.as_path(), paths.build))
    }
}

pub struct RecordingDirectory(pub PathBuf);

impl From<(&Path, &str)> for RecordingDirectory {
    fn from((data, profile): (&Path, &str)) -> Self {
        Self(data.join("profiles").join(profile).join("recording"))
    }
}

impl From<&Paths> for RecordingDirectory {
    fn from(paths: &Paths) -> Self {
        Self::from((paths.data.as_path(), paths.profile.id.as_str()))
    }
}

#[derive(Clone, Copy)]
struct SettingsCandidatesInput<'a>(&'a Path, Option<&'a str>);

impl From<SettingsCandidatesInput<'_>> for Vec<PathBuf> {
    fn from(SettingsCandidatesInput(base, suffix): SettingsCandidatesInput<'_>) -> Self {
        let mut candidates = Self::new();
        if let Some(suffix) = suffix {
            candidates.push(base.join(suffix).join("settings.ron"));
        }
        candidates.push(base.join("settings.ron"));
        candidates
    }
}

impl From<SettingsFile<'_>> for Vec<PathBuf> {
    fn from(SettingsFile(paths): SettingsFile<'_>) -> Self {
        let suffix = match BUILD_PROFILE {
            "release" | "local" => None,
            other => Some(other),
        };
        Self::from(SettingsCandidatesInput(paths.config.as_path(), suffix))
    }
}

impl From<(Profile, PathBuf)> for Paths {
    fn from((profile, data): (Profile, PathBuf)) -> Self {
        assert!(data.is_absolute(), "profile data root must be absolute");
        let native = NativePaths::from((data.as_path(), Environment::from(()).data_dir.is_some()));
        Self {
            build: BUILD_PROFILE,
            profile,
            data,
            config: native.config,
            home: native.home,
            store_override: None,
            test: false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SettingsFile<'a>(pub &'a Paths);

impl From<SettingsFile<'_>> for PathBuf {
    fn from(file: SettingsFile<'_>) -> Self {
        let candidates = Vec::<Self>::from(file);
        candidates
            .iter()
            .find(|path| path.exists())
            .or_else(|| candidates.last())
            .cloned()
            .unwrap_or_else(|| file.0.config.join("settings.ron"))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct StateDirectory<'a>(pub &'a Paths);

impl From<StateDirectory<'_>> for PathBuf {
    fn from(StateDirectory(paths): StateDirectory<'_>) -> Self {
        paths.data.join("profiles").join(&paths.profile.id)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct StoreDirectory<'a>(pub &'a Paths);

impl From<StoreDirectory<'_>> for PathBuf {
    fn from(StoreDirectory(paths): StoreDirectory<'_>) -> Self {
        let dir = paths.store_override.as_deref().unwrap_or(&paths.data);
        let _ = EnsuredDir::from(dir);
        dir.to_path_buf()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    use crate::isolation::{BrowserProfilePrepared, CefDirectory};

    use super::*;

    #[test]
    fn isolated_settings_resolve_only_inside_the_fixture_directory() {
        let fixture = tempfile::tempdir().unwrap();
        let native = NativePaths::from((fixture.path(), true));
        let paths = Paths {
            build: "dev",
            profile: Profile::from("onboarding"),
            data: fixture.path().to_path_buf(),
            config: native.config,
            home: native.home,
            store_override: None,
            test: true,
        };
        let config = fixture.path().join("config");
        fs::create_dir_all(&config).unwrap();
        let settings = config.join("settings.ron");
        fs::write(&settings, "(appearance: (locale: \"ja\"))").unwrap();
        assert_eq!(PathBuf::from(SettingsFile(&paths)), settings);
        let configured = PathBuf::from("/real-user/.codex");
        let agent = AgentConfigDirectory::from((&paths, Some(configured.clone()), ".codex")).0;
        assert!(agent.starts_with(fixture.path()));
        assert_ne!(agent, configured);
        for path in [
            paths.config.join("projects"),
            paths.data.join("agents"),
            paths.data.join("lsp"),
            ToolHome::from(&paths).0,
            PathBuf::from(StateDirectory(&paths)),
        ] {
            assert!(path.starts_with(fixture.path()), "{path:?}");
        }
    }

    #[test]
    fn recording_dir_is_nested_under_profile() {
        assert_eq!(
            RecordingDirectory::from((Path::new("/data/Vmux"), "personal")).0,
            PathBuf::from("/data/Vmux/profiles/personal/recording")
        );
    }

    #[test]
    fn recording_dir_test_profile_is_nested() {
        assert_eq!(
            RecordingDirectory::from((Path::new("/data/Vmux"), "test")).0,
            PathBuf::from("/data/Vmux/profiles/test/recording")
        );
    }

    #[test]
    fn sanitize_profile_keeps_safe_and_defaults_empty() {
        assert_eq!(Profile::from("test").id, "test");
        assert_eq!(Profile::from("Test").id, "test");
        assert_eq!(Profile::from("").id, "personal");
        assert_eq!(Profile::from("  ").id, "personal");
        assert_eq!(Profile::from("a/b").id, "a-b");
        assert_eq!(Profile::from("../evil").id, "evil");
    }

    #[test]
    fn session_environment_reads_env() {
        let prev = env::var("VMUX_TEST").ok();
        unsafe { env::set_var("VMUX_TEST", "1") };
        assert!(SessionEnvironment::from(()).test);
        unsafe { env::remove_var("VMUX_TEST") };
        assert!(!SessionEnvironment::from(()).test);
        if let Some(p) = prev {
            unsafe { env::set_var("VMUX_TEST", p) };
        }
    }

    #[test]
    fn active_profile_name_reads_and_sanitizes_env() {
        let prev = env::var("VMUX_PROFILE").ok();
        unsafe { env::set_var("VMUX_PROFILE", "Test/X") };
        assert_eq!(Profile::from(()).id, "test-x");
        unsafe { env::remove_var("VMUX_PROFILE") };
        assert_eq!(Profile::from(()).id, "personal");
        if let Some(p) = prev {
            unsafe { env::set_var("VMUX_PROFILE", p) };
        }
    }

    #[test]
    fn local_and_dev_reuse_browser_cookies_without_mixing_named_profiles() {
        let directory = tempfile::tempdir().unwrap();
        let mut local = Paths::from((Profile::from("personal"), directory.path().to_path_buf()));
        local.build = "local";
        let mut dev = local.clone();
        dev.build = "dev";
        let local_cef = PathBuf::from(CefDirectory(&local));
        fs::create_dir_all(&local_cef).unwrap();
        fs::write(local_cef.join("Cookies"), b"persisted session").unwrap();
        assert_eq!(
            fs::read(PathBuf::from(CefDirectory(&dev)).join("Cookies")).unwrap(),
            b"persisted session"
        );
        dev.profile = Profile::from("work");
        assert!(!PathBuf::from(CefDirectory(&dev)).join("Cookies").exists());
    }

    #[test]
    fn browser_profile_adopts_legacy_local_data_once_without_overwriting_it() {
        let directory = tempfile::tempdir().unwrap();
        let mut paths = Paths::from((Profile::from("personal"), directory.path().to_path_buf()));
        paths.build = "dev";
        let state = PathBuf::from(StateDirectory(&paths));
        let legacy = state.join("cef/local-worktree-a");
        fs::create_dir_all(&legacy).unwrap();
        fs::write(legacy.join("Cookies"), b"existing login").unwrap();
        BrowserProfilePrepared::try_from(&paths).unwrap();
        assert_eq!(
            fs::read(PathBuf::from(CefDirectory(&paths)).join("Cookies")).unwrap(),
            b"existing login"
        );
        let other = state.join("cef/local-worktree-b");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("Cookies"), b"other login").unwrap();
        BrowserProfilePrepared::try_from(&paths).unwrap();
        assert_eq!(
            fs::read(PathBuf::from(CefDirectory(&paths)).join("Cookies")).unwrap(),
            b"existing login"
        );
        assert_eq!(fs::read(legacy.join("Cookies")).unwrap(), b"existing login");
        assert_eq!(fs::read(other.join("Cookies")).unwrap(), b"other login");
    }

    #[cfg(unix)]
    #[test]
    fn copied_browser_profile_cannot_link_back_to_live_data() {
        let live = tempfile::tempdir().unwrap();
        let copy = tempfile::tempdir().unwrap();
        let mut paths = Paths::from((Profile::from("personal"), copy.path().to_path_buf()));
        paths.build = "dev";
        fs::write(live.path().join("Cookies"), b"live login").unwrap();
        fs::create_dir_all(PathBuf::from(StateDirectory(&paths)).join("cef")).unwrap();
        symlink(live.path(), PathBuf::from(CefDirectory(&paths))).unwrap();
        let error = BrowserProfilePrepared::try_from(&paths).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(
            fs::read(live.path().join("Cookies")).unwrap(),
            b"live login"
        );
    }

    #[cfg(unix)]
    #[test]
    fn dangling_browser_profile_link_recovers_without_blocking_startup() {
        let directory = tempfile::tempdir().unwrap();
        let mut paths = Paths::from((Profile::from("personal"), directory.path().to_path_buf()));
        paths.build = "dev";
        let state = PathBuf::from(StateDirectory(&paths));
        let cef = PathBuf::from(CefDirectory(&paths));
        fs::create_dir_all(state.join("cef")).unwrap();
        symlink("local-removed", &cef).unwrap();
        BrowserProfilePrepared::try_from(&paths).unwrap();
        assert!(cef.symlink_metadata().is_err());
        fs::create_dir_all(state.join("cef/local-existing")).unwrap();
        symlink("local-removed", &cef).unwrap();
        BrowserProfilePrepared::try_from(&paths).unwrap();
        assert!(cef.is_dir());
        assert_eq!(
            fs::read_link(&cef).unwrap(),
            PathBuf::from("local-existing")
        );
    }

    #[test]
    fn copied_store_and_runtime_are_separate_from_normal_data() {
        let directory = tempfile::tempdir().unwrap();
        let mut local = Paths::from((Profile::from("personal"), directory.path().join("normal")));
        local.build = "local";
        let mut dev = local.clone();
        dev.build = "dev";
        fs::write(
            PathBuf::from(StoreDirectory(&local)).join("store.ron"),
            b"workspace",
        )
        .unwrap();
        assert_eq!(
            fs::read(PathBuf::from(StoreDirectory(&dev)).join("store.ron")).unwrap(),
            b"workspace"
        );
        assert_ne!(RuntimeData::from(&local).0, RuntimeData::from(&dev).0);
        dev = Paths::from((Profile::from("personal"), directory.path().join("copy")));
        dev.build = "dev";
        assert!(
            !PathBuf::from(StoreDirectory(&dev))
                .join("store.ron")
                .exists()
        );
        assert!(RuntimeData::from(&dev).0.starts_with(&dev.data));
    }

    #[test]
    fn test_sessions_use_mock_keychain() {
        assert_eq!(
            CefKeychainSwitches::from(true).0,
            ["use-mock-keychain"].as_slice()
        );
    }

    #[test]
    fn interactive_sessions_use_real_keychain() {
        assert!(CefKeychainSwitches::from(false).0.is_empty());
    }

    #[test]
    fn settings_live_in_dot_vmux_not_data_dir() {
        let directory = tempfile::tempdir().unwrap();
        for isolated in [false, true] {
            let data = directory
                .path()
                .join(if isolated { "copied" } else { "native" });
            let native = NativePaths::from((data.as_path(), isolated));
            let paths = Paths {
                build: "dev",
                profile: Profile::from("personal"),
                data,
                config: native.config,
                home: native.home,
                store_override: None,
                test: false,
            };
            for candidate in Vec::<PathBuf>::from(SettingsFile(&paths)) {
                assert!(candidate.starts_with(&paths.config));
                if isolated {
                    assert!(candidate.starts_with(paths.data.join("config")));
                } else {
                    assert!(!candidate.starts_with(&paths.data));
                }
            }
        }
    }

    #[test]
    fn settings_candidates_prefer_per_build_override_then_shared() {
        let base = PathBuf::from("/base");
        assert_eq!(
            Vec::<PathBuf>::from(SettingsCandidatesInput(base.as_path(), None)),
            vec![base.join("settings.ron")]
        );
        assert_eq!(
            Vec::<PathBuf>::from(SettingsCandidatesInput(base.as_path(), Some("dev"))),
            vec![
                base.join("dev").join("settings.ron"),
                base.join("settings.ron"),
            ]
        );
    }
}
