use std::error::Error;
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;

use bevy_ecs::prelude::Component;
use serde::Deserialize;
use vmux_manifest::manifest::FeatureManifest;

use crate::Result;
use crate::temporary::Temporary;

pub struct MetadataFile(pub PathBuf);

pub struct CargoDeclaration(pub Option<Declaration>);

impl TryFrom<&MetadataFile> for CargoDeclaration {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(file: &MetadataFile) -> Result<Self> {
        let value: toml::Value = toml::from_str(&String::try_from(file)?)?;
        let Some(configuration) = value
            .get("workspace")
            .and_then(|value| value.get("metadata"))
            .and_then(|value| value.get("vmux"))
            .and_then(|value| value.get("dx"))
        else {
            return Ok(Self(None));
        };
        Ok(Self(Some(configuration.clone().try_into()?)))
    }
}

pub struct LoadedFeatureManifest(pub FeatureManifest);

impl TryFrom<&MetadataFile> for LoadedFeatureManifest {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(file: &MetadataFile) -> Result<Self> {
        Ok(Self(FeatureManifest::try_parse(&String::try_from(file)?)?))
    }
}

impl TryFrom<&MetadataFile> for String {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(file: &MetadataFile) -> Result<Self> {
        let (handle, metadata) =
            crate::platform::OpenedReadNonblockCloexecWithMetadata::try_from(file.0.as_ref())
                .map(|value| value.0)?;
        if !metadata.is_file() {
            return Err("Workspace CLI metadata must be a regular file".into());
        }
        let mut text = Self::new();
        handle.take(1024 * 1024 + 1).read_to_string(&mut text)?;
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
pub struct Executable {
    pub path: PathBuf,
    _temporary: Arc<Temporary>,
}

impl From<(PathBuf, Arc<Temporary>)> for Executable {
    fn from((path, temporary): (PathBuf, Arc<Temporary>)) -> Self {
        Self {
            path,
            _temporary: temporary,
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::ffi::CString;

    use super::*;

    #[test]
    fn metadata_file_rejects_fifo_without_blocking() {
        let temp = tempfile::tempdir().unwrap();
        let fifo = temp.path().join("Cargo.toml");
        let c_fifo = CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(CargoDeclaration::try_from(&MetadataFile(fifo)).is_err());
    }
}
