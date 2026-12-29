use std::io;
use std::path::{Path, PathBuf};

use crate::Paths;
use crate::platform::NativeHome;
use crate::storage::fs::PreparedBrowserProfile;

impl Paths {
    pub fn tool_home(&self) -> PathBuf {
        if self.isolated() {
            self.profile().join("home")
        } else {
            self.home.clone()
        }
    }

    pub fn isolated(&self) -> bool {
        self.test || self.config == self.data.join("config")
    }

    pub fn isolates_agent_home(&self) -> bool {
        self.isolated() && !crate::Environment::current().demo_agent_auth
    }

    pub fn agent_config_directory(&self, configured: Option<PathBuf>, name: &str) -> PathBuf {
        if self.isolates_agent_home() {
            return self.tool_home().join(name);
        }
        configured
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or_else(|| NativeHome::from(()).0.join(name))
    }

    pub fn cef_cache(&self) -> Option<String> {
        let dir = self.cef_directory();
        let resolved = dir.canonicalize().unwrap_or(dir);
        resolved.to_str().map(str::to_owned)
    }

    pub(crate) fn cef_directory(&self) -> PathBuf {
        let profile = self.profile();
        if self.test || self.build == "release" {
            profile
        } else {
            profile.join("cef").join("local")
        }
    }

    pub fn prepare_browser_profile(&self) -> io::Result<()> {
        let destination = self.cef_directory();
        self.validate_browser_directory(&destination)?;
        if self.test || self.build == "release" {
            return Ok(());
        }
        PreparedBrowserProfile::try_from(destination.as_path()).map(|_| ())
    }

    fn validate_browser_directory(&self, directory: &Path) -> io::Result<()> {
        let mut existing = directory;
        while !existing.exists() {
            let Some(parent) = existing.parent() else {
                return Ok(());
            };
            existing = parent;
        }
        if self.data.exists()
            && !existing
                .canonicalize()?
                .starts_with(self.data.canonicalize()?)
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Vmux browser profile resolves outside VMUX_DATA_DIR; copy its contents instead of linking to live data",
            ));
        }
        Ok(())
    }
}
