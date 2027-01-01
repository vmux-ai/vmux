use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::{env, process};

use vmux_profile::{Paths, PathsIsolated, Product, Profile, StateDirectory};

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
    let paths = Paths::from(());
    let profile_dir = PathBuf::from(StateDirectory(&paths));

    assert!(PathsIsolated::from(&paths).0);
    assert!(
        paths.data.starts_with(&expected_root),
        "expected {:?} under {:?}",
        paths.data,
        expected_root
    );
    assert!(
        profile_dir.ends_with(Path::new("profiles").join("test")),
        "expected test profile dir, got {:?}",
        profile_dir
    );
    assert!(
        !profile_dir.ends_with(Path::new("profiles").join("personal")),
        "test profile must never resolve to personal: {:?}",
        profile_dir
    );
    if let Some(real_data) = native_user_data_root() {
        assert!(!paths.data.starts_with(&real_data));
        assert!(!profile_dir.starts_with(&real_data));
    }
    if let Some(home) = env::var_os("HOME") {
        let real_config = PathBuf::from(home).join(Product::CONFIG_NAME);
        assert!(!paths.config.starts_with(&real_config));
    }

    let explicit_profile = Paths::from(Profile::from("work"));
    assert!(PathsIsolated::from(&explicit_profile).0);
    assert!(explicit_profile.data.starts_with(&expected_root));
    assert!(
        PathBuf::from(StateDirectory(&explicit_profile))
            .ends_with(Path::new("profiles").join("work"))
    );
}

#[test]
fn explicit_personal_vmux_profile_stays_isolated_while_named_profile_preserves_native_paths() {
    let expected_root = env::temp_dir().join(format!("vmux-test-{}", process::id()));
    {
        let _env = EnvGuard::isolate(&[("VMUX_PROFILE", Some(Path::new("personal")))]);
        let paths = Paths::from(());
        assert!(PathsIsolated::from(&paths).0);
        assert!(paths.data.starts_with(&expected_root));
        assert!(
            PathBuf::from(StateDirectory(&paths)).ends_with(Path::new("profiles").join("test"))
        );
    }

    let _env = EnvGuard::isolate(&[("VMUX_PROFILE", Some(Path::new("host-probe")))]);
    let paths = Paths::from(());
    assert!(!PathsIsolated::from(&paths).0);
    if let Some(real_data) = native_user_data_root() {
        assert_eq!(paths.data, real_data);
        assert_eq!(
            PathBuf::from(StateDirectory(&paths)),
            real_data.join("profiles/host-probe")
        );
    }
    if let Some(home) = env::var_os("HOME") {
        assert_eq!(paths.config, PathBuf::from(home).join(Product::CONFIG_NAME));
    }
}

#[test]
fn explicit_vmux_data_dir_overrides_cargo_test_isolation() {
    let directory = tempfile::tempdir().unwrap();
    let _env = EnvGuard::isolate(&[("VMUX_DATA_DIR", Some(directory.path()))]);
    let paths = Paths::from(());

    assert!(PathsIsolated::from(&paths).0);
    assert_eq!(paths.data, directory.path());
    assert_eq!(
        PathBuf::from(StateDirectory(&paths)),
        directory.path().join("profiles").join("personal")
    );
}
