use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ron::extensions::Extensions;
use ron::ser::{self, PrettyConfig};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use vmux_path::{AtomicPublication, BoundedRegular, SecurePath, TempSequence};

use crate::document::{DocumentFormat, DocumentStoreConfig, DocumentStoreError, DocumentWriteMode};

#[derive(Deserialize)]
struct VersionHeader {
    #[serde(default)]
    version: Option<u32>,
}

#[derive(Clone)]
pub(crate) struct DocumentLoadSpec {
    pub(crate) path: PathBuf,
    pub(crate) format: DocumentFormat,
    pub(crate) schema_version: Option<u32>,
    pub(crate) max_bytes: u64,
    pub(crate) recover_corrupt: bool,
}

pub(crate) enum DocumentReadOutcome<T> {
    Loaded {
        value: T,
        existed: bool,
        migrated_from: Option<u32>,
    },
    Recovered {
        value: T,
        backup_path: PathBuf,
        error: DocumentStoreError,
    },
}

impl<T: Default + DeserializeOwned>
    TryFrom<(DocumentLoadSpec, Option<fn(u32, &str) -> Result<T, String>>)>
    for DocumentReadOutcome<T>
{
    type Error = DocumentStoreError;

    fn try_from(
        (spec, migrate): (DocumentLoadSpec, Option<fn(u32, &str) -> Result<T, String>>),
    ) -> Result<Self, Self::Error> {
        let Some(raw) =
            Option::<String>::try_from(BoundedRegular(spec.path.as_ref(), spec.max_bytes))
                .map_err(|error| DocumentStoreError::Io(error.to_string()))?
        else {
            return Ok(Self::Loaded {
                value: T::default(),
                existed: false,
                migrated_from: None,
            });
        };
        let parsed: Result<(T, Option<u32>), DocumentStoreError> = match spec.schema_version {
            None => match spec.format {
                DocumentFormat::Ron => ron::from_str::<T>(&raw)
                    .map(|value| (value, None))
                    .map_err(|error| DocumentStoreError::Decode(error.to_string())),
                DocumentFormat::Json => serde_json::from_str::<T>(&raw)
                    .map(|value| (value, None))
                    .map_err(|error| DocumentStoreError::Decode(error.to_string())),
            },
            Some(expected) => {
                let header = match spec.format {
                    DocumentFormat::Ron => ron::Options::default()
                        .with_default_extension(Extensions::IMPLICIT_SOME)
                        .from_str::<VersionHeader>(&raw)
                        .map_err(|error| DocumentStoreError::Decode(error.to_string())),
                    DocumentFormat::Json => serde_json::from_str::<VersionHeader>(&raw)
                        .map_err(|error| DocumentStoreError::Decode(error.to_string())),
                };
                match header {
                    Err(error) => Err(error),
                    Ok(header) => {
                        let found = header.version.unwrap_or(0);
                        if header.version == Some(expected)
                            || (header.version.is_none() && expected == 0)
                        {
                            match spec.format {
                                DocumentFormat::Ron => ron::from_str::<T>(&raw)
                                    .map(|value| (value, None))
                                    .map_err(|error| DocumentStoreError::Decode(error.to_string())),
                                DocumentFormat::Json => serde_json::from_str::<T>(&raw)
                                    .map(|value| (value, None))
                                    .map_err(|error| DocumentStoreError::Decode(error.to_string())),
                            }
                        } else if let Some(migrate) = migrate {
                            migrate(found, &raw)
                                .map(|value| (value, Some(found)))
                                .map_err(DocumentStoreError::Migration)
                        } else {
                            Err(DocumentStoreError::UnsupportedVersion { found, expected })
                        }
                    }
                }
            }
        };
        match parsed {
            Ok((value, migrated_from)) => Ok(Self::Loaded {
                value,
                existed: true,
                migrated_from,
            }),
            Err(error) if !spec.recover_corrupt => Err(error),
            Err(error) => {
                let backup_path = CorruptBackupPath::from(spec.path.as_path()).0;
                fs::rename(&spec.path, &backup_path)
                    .map_err(|io_error| DocumentStoreError::BackupFailed(io_error.to_string()))?;
                Ok(Self::Recovered {
                    value: T::default(),
                    backup_path,
                    error,
                })
            }
        }
    }
}

struct CorruptBackupPath(PathBuf);

impl From<&Path> for CorruptBackupPath {
    fn from(path: &Path) -> Self {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let seq = TempSequence::from(()).0;
        let mut candidate = OsString::from(path.as_os_str());
        if seq == 0 {
            candidate.push(format!(".corrupt.{timestamp}.bak"));
        } else {
            candidate.push(format!(".corrupt.{timestamp}-{seq}.bak"));
        }
        let target = PathBuf::from(candidate);
        if target.exists() {
            let mut fallback = OsString::from(path.as_os_str());
            let extra = TempSequence::from(()).0;
            fallback.push(format!(".corrupt.{timestamp}-{extra}.bak"));
            return Self(PathBuf::from(fallback));
        }
        Self(target)
    }
}

#[derive(Clone)]
pub(crate) struct DocumentWriteSpec {
    pub(crate) path: PathBuf,
    pub(crate) bytes: Vec<u8>,
    pub(crate) mode: DocumentWriteMode,
    pub(crate) skip_unchanged: bool,
    pub(crate) max_bytes: u64,
}

impl<T: Serialize> TryFrom<(PathBuf, &DocumentStoreConfig<T>, &T)> for DocumentWriteSpec {
    type Error = DocumentStoreError;

    fn try_from(
        (path, config, value): (PathBuf, &DocumentStoreConfig<T>, &T),
    ) -> Result<Self, Self::Error> {
        let mut text = match (config.format, config.pretty) {
            (DocumentFormat::Ron, true) => ser::to_string_pretty(value, PrettyConfig::new())
                .map_err(|error| DocumentStoreError::Encode(error.to_string()))?,
            (DocumentFormat::Ron, false) => ser::to_string(value)
                .map_err(|error| DocumentStoreError::Encode(error.to_string()))?,
            (DocumentFormat::Json, true) => serde_json::to_string_pretty(value)
                .map_err(|error| DocumentStoreError::Encode(error.to_string()))?,
            (DocumentFormat::Json, false) => serde_json::to_string(value)
                .map_err(|error| DocumentStoreError::Encode(error.to_string()))?,
        };
        if config.trailing_newline {
            text.push('\n');
        }
        let bytes = text.into_bytes();
        if bytes.len() as u64 > config.max_bytes {
            return Err(DocumentStoreError::Encode(format!(
                "encoded document ({} bytes) exceeds max_bytes ({})",
                bytes.len(),
                config.max_bytes
            )));
        }
        Ok(Self {
            path,
            bytes,
            mode: config.write_mode,
            skip_unchanged: config.skip_unchanged_writes,
            max_bytes: config.max_bytes,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DocumentWriteOutcome {
    pub(crate) skipped: bool,
}

impl TryFrom<DocumentWriteSpec> for DocumentWriteOutcome {
    type Error = DocumentStoreError;

    fn try_from(spec: DocumentWriteSpec) -> Result<Self, Self::Error> {
        if spec.skip_unchanged
            && Vec::<u8>::try_from(BoundedRegular(spec.path.as_ref(), spec.max_bytes))
                .is_ok_and(|current| current == spec.bytes)
        {
            return Ok(Self { skipped: true });
        }
        let write_result = match spec.mode {
            DocumentWriteMode::Default => {
                AtomicPublication::from((spec.path.as_ref(), spec.bytes.as_ref())).result
            }
            DocumentWriteMode::Private => {
                AtomicPublication::from((
                    spec.path.as_ref(),
                    spec.bytes.as_ref(),
                    SecurePath::PRIVATE_FILE_MODE,
                ))
                .result
            }
            DocumentWriteMode::Mode(mode) => {
                AtomicPublication::from((spec.path.as_ref(), spec.bytes.as_ref(), mode)).result
            }
        };
        write_result.map_err(|error| DocumentStoreError::Io(error.to_string()))?;
        Ok(Self { skipped: false })
    }
}
