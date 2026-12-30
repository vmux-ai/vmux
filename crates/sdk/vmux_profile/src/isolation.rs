use std::io;
use std::path::PathBuf;

use crate::platform::NativeHome;
use crate::storage::fs::PreparedBrowserProfile;
use crate::{Environment, Paths};

pub(crate) struct CefDirectory(pub(crate) PathBuf);

impl From<&Paths> for CefDirectory {
    fn from(paths: &Paths) -> Self {
        let profile = paths.profile();
        if paths.test || paths.build == "release" {
            Self(profile)
        } else {
            Self(profile.join("cef").join("local"))
        }
    }
}

pub(crate) struct BrowserProfilePrepared;

impl TryFrom<&Paths> for BrowserProfilePrepared {
    type Error = io::Error;

    fn try_from(paths: &Paths) -> io::Result<Self> {
        let destination = CefDirectory::from(paths).0;
        let mut existing = destination.as_path();
        while !existing.exists() {
            let Some(parent) = existing.parent() else {
                break;
            };
            existing = parent;
        }
        if existing.exists()
            && paths.data.exists()
            && !existing
                .canonicalize()?
                .starts_with(paths.data.canonicalize()?)
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Vmux browser profile resolves outside VMUX_DATA_DIR; copy its contents instead of linking to live data",
            ));
        }
        if paths.test || paths.build == "release" {
            return Ok(Self);
        }
        PreparedBrowserProfile::try_from(destination.as_path()).map(|_| Self)
    }
}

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
        self.isolated() && !Environment::current().demo_agent_auth
    }

    pub fn agent_config_directory(&self, configured: Option<PathBuf>, name: &str) -> PathBuf {
        if self.isolates_agent_home() {
            return self.tool_home().join(name);
        }
        configured
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or_else(|| NativeHome::from(()).0.join(name))
    }
}

impl From<&Paths> for Option<String> {
    fn from(paths: &Paths) -> Self {
        let dir = CefDirectory::from(paths).0;
        let resolved = dir.canonicalize().unwrap_or(dir);
        resolved.to_str().map(str::to_owned)
    }
}
