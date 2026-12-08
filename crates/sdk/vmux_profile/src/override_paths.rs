use std::path::PathBuf;

use crate::{BUILD_PROFILE, PlatformDataBase, Product, Profile, ProfilePaths, SessionEnvironment};

impl ProfilePaths {
    pub fn for_profile(profile: Profile) -> Self {
        let base = PlatformDataBase(Self::native_home()).resolve();
        let test = SessionEnvironment::is_test();
        let mut data = base.join(Product::data_name());
        let mut isolated = false;
        if let Some(override_dir) = std::env::var_os("VMUX_DATA_DIR")
            && !override_dir.is_empty()
        {
            data = PathBuf::from(override_dir);
            assert!(data.is_absolute(), "VMUX_DATA_DIR must be an absolute path");
            isolated = true;
        }
        if test {
            data = data.join("test");
        }
        if data.is_relative() {
            data = std::env::current_dir()
                .expect("current directory unavailable")
                .join(data);
        }
        let (config, home) = Self::native_paths(&data, isolated || test);
        Self {
            build: BUILD_PROFILE,
            profile,
            data,
            config,
            home,
            store_override: None,
            test,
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
