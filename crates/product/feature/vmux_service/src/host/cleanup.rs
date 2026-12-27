use std::path::{Path, PathBuf};

use crate::platform::LegacyAgentBootedOut;

#[derive(Debug)]
pub struct LegacyRegistrations(Vec<PathBuf>);

impl LegacyRegistrations {
    pub fn current() -> std::io::Result<Self> {
        let Some(home) = vmux_path::UserHome::current() else {
            return Ok(Self(Vec::new()));
        };
        Self::in_directory(&PathBuf::from(home).join("Library/LaunchAgents"))
    }

    pub fn in_directory(dir: &Path) -> std::io::Result<Self> {
        let mut paths = Vec::new();
        if !dir.exists() {
            return Ok(Self(paths));
        }
        for path in crate::storage::service::ServiceFs(dir).read_dir_paths()? {
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if Self::label(name).is_some() {
                paths.push(path);
            }
        }
        Ok(Self(paths))
    }

    pub fn label(name: &str) -> Option<&str> {
        let stem = name.strip_suffix(".plist")?;
        let prefix = vmux_profile::Product::service_id();
        if stem == prefix || stem.starts_with(&format!("{prefix}.")) {
            Some(stem)
        } else {
            None
        }
    }

    pub fn paths(&self) -> &[PathBuf] {
        &self.0
    }

    pub fn cleanup(self) -> std::io::Result<usize> {
        for path in &self.0 {
            if let Some(name) = path.file_name().and_then(|name| name.to_str())
                && let Some(label) = Self::label(name)
            {
                let _ = LegacyAgentBootedOut::from(label);
            }
        }
        self.remove_files()
    }

    pub fn remove_files(self) -> std::io::Result<usize> {
        let count = self.0.len();
        for path in self.0 {
            match crate::storage::service::ServiceFs(&path).remove_file() {
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(count)
    }
}
