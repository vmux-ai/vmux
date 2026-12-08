use std::fs::OpenOptions;
use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy_ecs::prelude::Component;
use serde::Deserialize;
use vmux_feature::manifest::FeatureManifest;

use crate::Result;
use crate::temporary::Temporary;

pub struct MetadataFile(pub PathBuf);

impl MetadataFile {
    pub fn cargo(&self) -> Result<Option<Declaration>> {
        let value: toml::Value = toml::from_str(&self.text()?)?;
        let Some(configuration) = value
            .get("workspace")
            .and_then(|value| value.get("metadata"))
            .and_then(|value| value.get("vmux"))
            .and_then(|value| value.get("dx"))
        else {
            return Ok(None);
        };
        Ok(Some(configuration.clone().try_into()?))
    }

    pub fn feature(&self) -> Result<FeatureManifest> {
        Ok(FeatureManifest::try_parse(&self.text()?)?)
    }

    fn text(&self) -> Result<String> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC);
        let file = options.open(&self.0)?;
        if !file.metadata()?.is_file() {
            return Err("Workspace CLI metadata must be a regular file".into());
        }
        let mut text = String::new();
        file.take(1024 * 1024 + 1).read_to_string(&mut text)?;
        if text.len() > 1024 * 1024 {
            return Err("Workspace CLI metadata exceeds 1 MiB".into());
        }
        Ok(text)
    }
}

#[derive(Deserialize)]
pub struct Declaration {
    pub providers: Vec<Definition>,
}

#[derive(Deserialize)]
pub struct Definition {
    pub name: String,
    pub package: String,
    pub binary: String,
    pub manifest: PathBuf,
    pub cargo: Option<PathBuf>,
}

#[derive(Component, Clone)]
pub struct Executable(Arc<Prepared>);

impl Executable {
    pub fn new(path: PathBuf, temporary: Arc<Temporary>) -> Self {
        Self(Arc::new(Prepared {
            path,
            _temporary: temporary,
        }))
    }
}

pub struct ExecutableOps<'a>(pub &'a Executable);

impl<'a> ExecutableOps<'a> {
    pub fn path(&self) -> &'a Path {
        &self.0.0.path
    }
}

struct Prepared {
    path: PathBuf,
    _temporary: Arc<Temporary>,
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn metadata_file_rejects_fifo_without_blocking() {
        let temp = tempfile::tempdir().unwrap();
        let fifo = temp.path().join("Cargo.toml");
        let c_fifo = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(MetadataFile(fifo).cargo().is_err());
    }
}
