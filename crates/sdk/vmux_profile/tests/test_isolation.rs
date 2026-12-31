use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::{env, process};

use vmux_profile::{Paths, PathsIsolated, Product, Profile};

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct EnvGuard {
    _lock: MutexGuard<'static, ()>,
    saved: Vec<(&'static str, Option<OsString>)>,
}

impl EnvGuard {
    fn isolate(overrides: &[(&'static str, Option<&Path>)]) -> Self {
        let lock = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let keys = ["VMUX_DATA_DIR", "VMUX_PROFILE", "VMUX_TEST"];
        let mut saved = Vec::with_capacity(keys.len());
        for key in keys {
            saved.push((key, env::var_os(key)));
            unsafe {
                env::remove_var(key);
            }
        }
        for (key, value) in overrides {
            if let Some(path) = value {
                unsafe {
                    env::set_var(key, path);
                }
            }
        }
        Self { _lock: lock, saved }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, value) in &self.saved {
            unsafe {
                match value {
                    Some(previous) => env::set_var(key, previous),
                    None => env::remove_var(key),
                }
            }
        }
    }
}

fn native_user_data_root() -> Option<PathBuf> {
    let home = PathBuf::from(env::var_os("HOME")?);
    #[cfg(target_os = "macos")]
    let base = home.join("Library/Application Support");
    #[cfg(not(target_os = "macos"))]
    let base = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".local/share"));
    Some(base.join(Product::DATA_NAME))
}

#[test]
fn cargo_test_isolates_current_profile_paths_under_temp_dir_away_from_personal() {
    let _env = EnvGuard::isolate(&[]);
    let expected_root = env::temp_dir().join(format!("vmux-test-{}", process::id()));
    let paths = Paths::current();

    assert!(PathsIsolated::from(&paths).0);
    assert!(
        paths.shared_data().starts_with(&expected_root),
        "expected {:?} under {:?}",
        paths.shared_data(),
        expected_root
    );
    assert!(
        paths
            .profile()
            .ends_with(Path::new("profiles").join("test")),
        "expected test profile dir, got {:?}",
        paths.profile()
    );
    assert!(
        !paths
            .profile()
            .ends_with(Path::new("profiles").join("personal")),
        "test profile must never resolve to personal: {:?}",
        paths.profile()
    );
    if let Some(real_data) = native_user_data_root() {
        assert!(!paths.shared_data().starts_with(&real_data));
        assert!(!paths.profile().starts_with(&real_data));
    }
    if let Some(home) = env::var_os("HOME") {
        let real_config = PathBuf::from(home).join(Product::CONFIG_NAME);
        assert!(!paths.config().starts_with(&real_config));
    }

    let explicit_profile = Paths::for_profile(Profile::named("work"));
    assert!(PathsIsolated::from(&explicit_profile).0);
    assert!(explicit_profile.shared_data().starts_with(&expected_root));
    assert!(
        explicit_profile
            .profile()
            .ends_with(Path::new("profiles").join("work"))
    );
}

#[test]
fn explicit_personal_vmux_profile_stays_isolated_while_named_profile_preserves_native_paths() {
    let expected_root = env::temp_dir().join(format!("vmux-test-{}", process::id()));
    {
        let _env = EnvGuard::isolate(&[("VMUX_PROFILE", Some(Path::new("personal")))]);
        let paths = Paths::current();
        assert!(PathsIsolated::from(&paths).0);
        assert!(paths.shared_data().starts_with(&expected_root));
        assert!(
            paths
                .profile()
                .ends_with(Path::new("profiles").join("test"))
        );
    }

    let _env = EnvGuard::isolate(&[("VMUX_PROFILE", Some(Path::new("host-probe")))]);
    let paths = Paths::current();
    assert!(!PathsIsolated::from(&paths).0);
    if let Some(real_data) = native_user_data_root() {
        assert_eq!(paths.application_data(), real_data);
        assert_eq!(paths.profile(), real_data.join("profiles/host-probe"));
    }
    if let Some(home) = env::var_os("HOME") {
        assert_eq!(
            paths.config(),
            PathBuf::from(home).join(Product::CONFIG_NAME)
        );
    }
}

#[test]
fn explicit_vmux_data_dir_overrides_cargo_test_isolation() {
    let directory = tempfile::tempdir().unwrap();
    let _env = EnvGuard::isolate(&[("VMUX_DATA_DIR", Some(directory.path()))]);
    let paths = Paths::current();

    assert!(PathsIsolated::from(&paths).0);
    assert_eq!(paths.shared_data(), directory.path());
    assert_eq!(
        paths.profile(),
        directory.path().join("profiles").join("personal")
    );
}
