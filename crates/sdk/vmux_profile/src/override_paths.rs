use std::path::{Path, PathBuf};
use std::{env, process};

use crate::platform::NativeHome;
use crate::{BUILD_PROFILE, Environment, NativePaths, Paths, PlatformDataBase, Product, Profile};

struct CargoTestExecutable(bool);

impl From<&Path> for CargoTestExecutable {
    fn from(exe: &Path) -> Self {
        let Some(parent_name) = exe
            .parent()
            .and_then(|parent| parent.file_name())
            .and_then(|name| name.to_str())
        else {
            return Self(false);
        };
        let Some(stem) = exe.file_stem().and_then(|name| name.to_str()) else {
            return Self(false);
        };
        if parent_name == "deps" {
            return Self(stem.rsplit_once('-').is_some_and(|(_, hash)| {
                hash.len() >= 8 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
            }));
        }
        Self(parent_name.starts_with("rustdoctest") && stem == "rust_out")
    }
}

struct ResolvedProfileData {
    data: PathBuf,
    isolated: bool,
    test: bool,
    cargo_test_isolated: bool,
    profile_raw: Option<String>,
}

impl Default for ResolvedProfileData {
    fn default() -> Self {
        let env = Environment::current();
        let env_test = env.test;
        if let Some(mut data) = env.data_dir {
            assert!(data.is_absolute(), "VMUX_DATA_DIR must be an absolute path");
            if env_test {
                data = data.join("test");
            }
            return Self {
                data,
                isolated: true,
                test: env_test,
                cargo_test_isolated: false,
                profile_raw: env.profile_raw,
            };
        }
        let is_cargo_test = env.cargo_test_env
            && env::current_exe()
                .ok()
                .is_some_and(|exe| CargoTestExecutable::from(exe.as_path()).0);
        let has_explicit_non_personal = env
            .profile_raw
            .as_deref()
            .is_some_and(|raw| !raw.trim().is_empty() && Profile::named(raw).id() != "personal");
        if is_cargo_test && !has_explicit_non_personal {
            let mut data = env::temp_dir().join(format!("vmux-test-{}", process::id()));
            if env_test {
                data = data.join("test");
            }
            if data.is_relative() {
                data = env::current_dir()
                    .expect("current directory unavailable")
                    .join(data);
            }
            return Self {
                data,
                isolated: true,
                test: true,
                cargo_test_isolated: true,
                profile_raw: env.profile_raw,
            };
        }
        let base = PathBuf::from(PlatformDataBase(NativeHome::from(()).0));
        let mut data = base.join(Product::data_name());
        if env_test {
            data = data.join("test");
        }
        if data.is_relative() {
            data = env::current_dir()
                .expect("current directory unavailable")
                .join(data);
        }
        Self {
            data,
            isolated: env_test,
            test: env_test,
            cargo_test_isolated: false,
            profile_raw: env.profile_raw,
        }
    }
}

impl From<&ResolvedProfileData> for Profile {
    fn from(resolved: &ResolvedProfileData) -> Self {
        if resolved.cargo_test_isolated {
            Self::named("test")
        } else {
            Self::named(resolved.profile_raw.as_deref().unwrap_or_default())
        }
    }
}

impl From<(Profile, ResolvedProfileData)> for Paths {
    fn from((profile, resolved): (Profile, ResolvedProfileData)) -> Self {
        let native = NativePaths::from((resolved.data.as_path(), resolved.isolated));
        Self {
            build: BUILD_PROFILE,
            profile,
            data: resolved.data,
            config: native.config,
            home: native.home,
            store_override: None,
            test: resolved.test,
        }
    }
}

impl Paths {
    pub fn current() -> Self {
        let resolved = ResolvedProfileData::default();
        Self::from((Profile::from(&resolved), resolved))
    }

    pub fn for_profile(profile: Profile) -> Self {
        Self::from((profile, ResolvedProfileData::default()))
    }

    pub fn isolated_at(profile: Profile, data: PathBuf) -> Self {
        assert!(data.is_absolute(), "profile data root must be absolute");
        Self {
            build: BUILD_PROFILE,
            profile,
            config: data.join("config"),
            home: data.join("home"),
            data,
            store_override: None,
            test: true,
        }
    }

    pub fn with_store(mut self, store: PathBuf) -> Self {
        assert!(store.is_absolute(), "store directory must be absolute");
        self.store_override = Some(store);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cargo_test_executable_classifier_distinguishes_test_harnesses_from_product_binaries() {
        for test_exe in [
            "/repo/target/debug/deps/vmux_profile-0123456789abcdef",
            "/repo/target/release/deps/test_isolation-abcdef0123456789",
            "/repo/target/aarch64-apple-darwin/debug/deps/vmux_bookmark-fedcba9876543210",
            "C:/repo/target/debug/deps/vmux_profile-0123456789abcdef.exe",
            "/tmp/rustdoctestabc123/rust_out",
        ] {
            assert!(
                CargoTestExecutable::from(Path::new(test_exe)).0,
                "expected Cargo test harness match for {test_exe}"
            );
        }

        for non_test_exe in [
            "/repo/target/debug/vmux",
            "/repo/target/release/vmux_desktop",
            "/Applications/Vmux.app/Contents/MacOS/Vmux",
            "/repo/target/debug/examples/bookmark_demo",
            "/repo/target/debug/build/vmux_profile-0123456789abcdef/build-script-build",
            "/repo/target/debug/deps/vmux",
            "/repo/target/debug/deps/vmux-nothexhash",
            "/usr/local/bin/vmux-1234567890abcdef",
        ] {
            assert!(
                !CargoTestExecutable::from(Path::new(non_test_exe)).0,
                "did not expect Cargo test harness match for {non_test_exe}"
            );
        }
    }
}
