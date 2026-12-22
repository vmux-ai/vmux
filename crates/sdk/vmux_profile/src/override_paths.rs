use std::path::{Path, PathBuf};

use crate::platform::{Platform, ProfilePlatform};
use crate::{BUILD_PROFILE, PlatformDataBase, Product, Profile, ProfilePaths, SessionEnvironment};

struct ResolvedProfileData {
    data: PathBuf,
    isolated: bool,
    test: bool,
    cargo_test_isolated: bool,
}

impl ResolvedProfileData {
    fn resolve() -> Self {
        let env_test = SessionEnvironment::is_test();
        if let Some(override_dir) = std::env::var_os("VMUX_DATA_DIR")
            && !override_dir.is_empty()
        {
            let mut data = PathBuf::from(override_dir);
            assert!(data.is_absolute(), "VMUX_DATA_DIR must be an absolute path");
            if env_test {
                data = data.join("test");
            }
            return Self {
                data,
                isolated: true,
                test: env_test,
                cargo_test_isolated: false,
            };
        }
        if Self::is_cargo_test_process() && !Self::has_explicit_non_personal_profile() {
            let mut data = std::env::temp_dir().join(format!("vmux-test-{}", std::process::id()));
            if env_test {
                data = data.join("test");
            }
            if data.is_relative() {
                data = std::env::current_dir()
                    .expect("current directory unavailable")
                    .join(data);
            }
            return Self {
                data,
                isolated: true,
                test: true,
                cargo_test_isolated: true,
            };
        }
        let base = PlatformDataBase(Platform::native_home()).resolve();
        let mut data = base.join(Product::data_name());
        if env_test {
            data = data.join("test");
        }
        if data.is_relative() {
            data = std::env::current_dir()
                .expect("current directory unavailable")
                .join(data);
        }
        Self {
            data,
            isolated: env_test,
            test: env_test,
            cargo_test_isolated: false,
        }
    }

    fn current_profile(&self) -> Profile {
        if self.cargo_test_isolated {
            Profile::named("test")
        } else {
            Profile::current()
        }
    }

    fn has_explicit_non_personal_profile() -> bool {
        let Ok(raw) = std::env::var("VMUX_PROFILE") else {
            return false;
        };
        !raw.trim().is_empty() && Profile::named(&raw).id() != "personal"
    }

    fn is_cargo_test_process() -> bool {
        let has_cargo_env = std::env::var_os("CARGO_MANIFEST_DIR")
            .is_some_and(|value| !value.is_empty())
            || std::env::var_os("NEXTEST_RUN_ID").is_some_and(|value| !value.is_empty());
        if !has_cargo_env {
            return false;
        }
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        Self::is_cargo_test_executable(&exe)
    }

    fn is_cargo_test_executable(exe: &Path) -> bool {
        let Some(parent_name) = exe
            .parent()
            .and_then(|parent| parent.file_name())
            .and_then(|name| name.to_str())
        else {
            return false;
        };
        let Some(stem) = exe.file_stem().and_then(|name| name.to_str()) else {
            return false;
        };
        if parent_name == "deps" {
            return stem.rsplit_once('-').is_some_and(|(_, hash)| {
                hash.len() >= 8 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
            });
        }
        parent_name.starts_with("rustdoctest") && stem == "rust_out"
    }
}

impl ProfilePaths {
    pub fn current() -> Self {
        let resolved = ResolvedProfileData::resolve();
        let profile = resolved.current_profile();
        Self::from_resolved(profile, resolved)
    }

    pub fn for_profile(profile: Profile) -> Self {
        Self::from_resolved(profile, ResolvedProfileData::resolve())
    }

    fn from_resolved(profile: Profile, resolved: ResolvedProfileData) -> Self {
        let (config, home) = Self::native_paths(&resolved.data, resolved.isolated);
        Self {
            build: BUILD_PROFILE,
            profile,
            data: resolved.data,
            config,
            home,
            store_override: None,
            test: resolved.test,
        }
    }

    pub fn isolated_at(profile: Profile, data: PathBuf) -> Self {
        assert!(data.is_absolute(), "profile data root must be absolute");
        let config = data.join("config");
        let home = data.join("home");
        Self {
            build: BUILD_PROFILE,
            profile,
            data,
            config,
            home,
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
                ResolvedProfileData::is_cargo_test_executable(Path::new(test_exe)),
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
                !ResolvedProfileData::is_cargo_test_executable(Path::new(non_test_exe)),
                "did not expect Cargo test harness match for {non_test_exe}"
            );
        }
    }
}
