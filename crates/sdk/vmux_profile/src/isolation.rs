use std::path::{Path, PathBuf};

use crate::ProfilePaths;

impl ProfilePaths {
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
        self.isolated() && std::env::var("VMUX_DEMO_AGENT_AUTH").ok().as_deref() != Some("1")
    }

    pub fn agent_config_directory(&self, configured: Option<PathBuf>, name: &str) -> PathBuf {
        if !self.isolates_agent_home() {
            if let Some(directory) = configured.filter(|dir| !dir.as_os_str().is_empty()) {
                return directory;
            }
            let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
            return home.join(name);
        }
        self.tool_home().join(name)
    }

    pub fn cef_cache(&self) -> Option<String> {
        let directory = self.cef_directory();
        directory
            .canonicalize()
            .unwrap_or(directory)
            .to_str()
            .map(str::to_owned)
    }

    pub(crate) fn cef_directory(&self) -> PathBuf {
        let profile = self.profile();
        if self.test || self.build == "release" {
            return profile;
        }
        profile.join("cef").join("local")
    }

    pub fn prepare_browser_profile(&self) -> std::io::Result<()> {
        let destination = self.cef_directory();
        self.validate_browser_directory(&destination)?;
        if self.test || self.build == "release" {
            return Ok(());
        }
        crate::driver::fs::ProfileFsDriver::prepare_browser_profile(&destination)
    }

    fn validate_browser_directory(&self, directory: &Path) -> std::io::Result<()> {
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
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Vmux browser profile resolves outside VMUX_DATA_DIR; copy its contents instead of linking to live data",
            ));
        }
        Ok(())
    }
}
