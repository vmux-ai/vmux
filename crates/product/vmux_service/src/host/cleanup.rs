use std::io;
use std::path::{Path, PathBuf};

use vmux_path::UserHome;
use vmux_profile::Product;

use crate::platform::LegacyAgentBootedOut;
use crate::storage::service::ServiceFs;

#[derive(Debug)]
pub struct LegacyRegistrations(Vec<PathBuf>);

impl AsRef<[PathBuf]> for LegacyRegistrations {
    fn as_ref(&self) -> &[PathBuf] {
        &self.0
    }
}

impl TryFrom<&Path> for LegacyRegistrations {
    type Error = io::Error;

    fn try_from(dir: &Path) -> io::Result<Self> {
        let mut paths = Vec::new();
        if !dir.exists() {
            return Ok(Self(paths));
        }
        let prefix = Product::service_id();
        let dotted = format!("{prefix}.");
        for path in Vec::<PathBuf>::try_from(ServiceFs(dir))? {
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let Some(stem) = name.strip_suffix(".plist") else {
                continue;
            };
            if stem == prefix || stem.starts_with(&dotted) {
                paths.push(path);
            }
        }
        Ok(Self(paths))
    }
}

impl TryFrom<()> for LegacyRegistrations {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        let Some(home) = UserHome::current() else {
            return Ok(Self(Vec::new()));
        };
        Self::try_from(PathBuf::from(home).join("Library/LaunchAgents").as_path())
    }
}

impl TryFrom<LegacyRegistrations> for usize {
    type Error = io::Error;

    fn try_from(registrations: LegacyRegistrations) -> io::Result<Self> {
        let count = registrations.0.len();
        for path in registrations.0 {
            match <()>::try_from(ServiceFs(&path)) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(count)
    }
}

pub(crate) type CleanupLegacyFn = Box<dyn FnOnce() -> io::Result<usize>>;

impl From<LegacyRegistrations> for CleanupLegacyFn {
    fn from(registrations: LegacyRegistrations) -> Self {
        Box::new(move || {
            let prefix = Product::service_id();
            let dotted = format!("{prefix}.");
            for path in &registrations.0 {
                if let Some(name) = path.file_name().and_then(|name| name.to_str())
                    && let Some(stem) = name.strip_suffix(".plist")
                    && (stem == prefix || stem.starts_with(&dotted))
                {
                    let _ = LegacyAgentBootedOut::from(stem);
                }
            }
            usize::try_from(registrations)
        })
    }
}
