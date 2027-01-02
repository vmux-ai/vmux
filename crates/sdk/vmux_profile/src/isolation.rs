use std::io;
use std::path::PathBuf;

use crate::platform::NativeHome;
use crate::storage::fs::PreparedBrowserProfile;
use crate::{Environment, Paths, StateDirectory};

pub(crate) struct CefDirectory<'a>(pub(crate) &'a Paths);

impl From<CefDirectory<'_>> for PathBuf {
    fn from(CefDirectory(paths): CefDirectory<'_>) -> Self {
        let profile = Self::from(StateDirectory(paths));
        if paths.test || paths.build == "release" {
            profile
        } else {
            profile.join("cef").join("local")
        }
    }
}

pub(crate) struct BrowserProfilePrepared;

impl TryFrom<&Paths> for BrowserProfilePrepared {
    type Error = io::Error;

    fn try_from(paths: &Paths) -> io::Result<Self> {
        let destination = PathBuf::from(CefDirectory(paths));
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

pub struct ToolHome(pub PathBuf);

impl From<&Paths> for ToolHome {
    fn from(paths: &Paths) -> Self {
        if PathsIsolated::from(paths).0 {
            Self(PathBuf::from(StateDirectory(paths)).join("home"))
        } else {
            Self(paths.home.clone())
        }
    }
}

pub struct PathsIsolated(pub bool);

impl From<&Paths> for PathsIsolated {
    fn from(paths: &Paths) -> Self {
        Self(paths.test || paths.config == paths.data.join("config"))
    }
}

pub struct AgentHomeIsolated(pub bool);

impl From<&Paths> for AgentHomeIsolated {
    fn from(paths: &Paths) -> Self {
        Self(PathsIsolated::from(paths).0 && !Environment::from(()).demo_agent_auth)
    }
}

pub struct AgentConfigDirectory(pub PathBuf);

impl From<(&Paths, Option<PathBuf>, &str)> for AgentConfigDirectory {
    fn from((paths, configured, name): (&Paths, Option<PathBuf>, &str)) -> Self {
        if AgentHomeIsolated::from(paths).0 {
            return Self(ToolHome::from(paths).0.join(name));
        }
        Self(
            configured
                .filter(|dir| !dir.as_os_str().is_empty())
                .unwrap_or_else(|| NativeHome::from(()).0.join(name)),
        )
    }
}

impl From<&Paths> for Option<String> {
    fn from(paths: &Paths) -> Self {
        let dir = PathBuf::from(CefDirectory(paths));
        let resolved = dir.canonicalize().unwrap_or(dir);
        resolved.to_str().map(str::to_owned)
    }
}
