use std::fmt;
use std::io::Write;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::Resource;

static NEXT_TEMP_DIR_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
pub enum TestDirError {
    CreateDir {
        path: PathBuf,
        source: std::io::Error,
    },
    WriteFile {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl fmt::Display for TestDirError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CreateDir { path, source } => {
                write!(
                    formatter,
                    "failed to create test directory {}: {source}",
                    path.display()
                )
            }
            Self::WriteFile { path, source } => {
                write!(
                    formatter,
                    "failed to write test file {}: {source}",
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for TestDirError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::CreateDir { source, .. } | Self::WriteFile { source, .. } => Some(source),
        }
    }
}

pub struct TestTempDir {
    guard: TempDirGuard,
}

impl TestTempDir {
    pub fn new(prefix: &str) -> Result<Self, TestDirError> {
        let guard = TempDirGuard::try_from(prefix)?;
        Ok(Self { guard })
    }

    pub fn path(&self) -> &Path {
        &self.guard.0
    }

    pub fn join(&self, relative: impl AsRef<Path>) -> PathBuf {
        self.guard.0.join(relative)
    }

    pub fn create_dir(&self, relative: impl AsRef<Path>) -> Result<PathBuf, TestDirError> {
        PathBuf::try_from(TempDirCreate(self.guard.0.join(relative)))
    }

    pub fn write_file(
        &self,
        relative: impl AsRef<Path>,
        contents: impl AsRef<[u8]>,
    ) -> Result<PathBuf, TestDirError> {
        PathBuf::try_from(TempFileWrite {
            path: self.guard.0.join(relative),
            contents: contents.as_ref(),
        })
    }
}

impl AsRef<Path> for TestTempDir {
    fn as_ref(&self) -> &Path {
        self.path()
    }
}

impl Deref for TestTempDir {
    type Target = Path;

    fn deref(&self) -> &Self::Target {
        self.path()
    }
}

#[derive(Resource)]
pub struct TempDirEnvironment(pub TestTempDir);

impl Deref for TempDirEnvironment {
    type Target = TestTempDir;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl AsRef<Path> for TempDirEnvironment {
    fn as_ref(&self) -> &Path {
        self.0.path()
    }
}

pub struct TempDirPlugin {
    pub prefix: String,
}

impl TempDirPlugin {
    pub fn new(prefix: impl Into<String>) -> Self {
        Self {
            prefix: prefix.into(),
        }
    }
}

impl Default for TempDirPlugin {
    fn default() -> Self {
        Self::new("vmux-test")
    }
}

impl Plugin for TempDirPlugin {
    fn build(&self, app: &mut App) {
        let dir = TestTempDir::new(&self.prefix).expect("create test temp directory");
        app.insert_resource(TempDirEnvironment(dir));
    }

    fn is_unique(&self) -> bool {
        false
    }
}

struct TempDirGuard(PathBuf);

impl TryFrom<&str> for TempDirGuard {
    type Error = TestDirError;

    fn try_from(prefix: &str) -> Result<Self, Self::Error> {
        let sanitized: String = prefix
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                    ch
                } else {
                    '-'
                }
            })
            .collect();
        let label = if sanitized.is_empty() {
            "vmux-test"
        } else {
            sanitized.as_str()
        };
        let base = std::env::temp_dir();
        let pid = std::process::id();
        for _ in 0..1024 {
            let seq = NEXT_TEMP_DIR_ID.fetch_add(1, Ordering::Relaxed);
            let path = base.join(format!("{label}-{pid}-{seq}"));
            match std::fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(source) => return Err(TestDirError::CreateDir { path, source }),
            }
        }
        let path = base.join(format!("{label}-{pid}"));
        Err(TestDirError::CreateDir {
            path,
            source: std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "exhausted unique test temp directory attempts",
            ),
        })
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct TempDirCreate(PathBuf);

impl TryFrom<TempDirCreate> for PathBuf {
    type Error = TestDirError;

    fn try_from(request: TempDirCreate) -> Result<Self, Self::Error> {
        std::fs::create_dir_all(&request.0).map_err(|source| TestDirError::CreateDir {
            path: request.0.clone(),
            source,
        })?;
        Ok(request.0)
    }
}

struct TempFileWrite<'a> {
    path: PathBuf,
    contents: &'a [u8],
}

impl TryFrom<TempFileWrite<'_>> for PathBuf {
    type Error = TestDirError;

    fn try_from(write: TempFileWrite<'_>) -> Result<Self, Self::Error> {
        if let Some(parent) = write.path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| TestDirError::CreateDir {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&write.path)
            .map_err(|source| TestDirError::WriteFile {
                path: write.path.clone(),
                source,
            })?;
        file.write_all(write.contents)
            .map_err(|source| TestDirError::WriteFile {
                path: write.path.clone(),
                source,
            })?;
        Ok(write.path)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn temp_dir_creates_isolated_directories_and_cleans_up_on_drop() {
        let first = TestTempDir::new("vmux test/a").expect("create first temp dir");
        let second = TestTempDir::new("vmux test/a").expect("create second temp dir");
        assert_ne!(first.path(), second.path());
        assert!(first.path().is_dir());
        assert!(second.path().is_dir());

        let as_ref_path: &Path = first.as_ref();
        assert_eq!(as_ref_path, first.path());
        assert_eq!(&*first, first.path());

        let nested = first
            .write_file("nested/dir/hello.txt", "world")
            .expect("write nested file");
        assert_eq!(nested, first.join("nested/dir/hello.txt"));
        assert_eq!(std::fs::read_to_string(&nested).unwrap(), "world");

        let sub = first.create_dir("empty/sub").expect("create nested dir");
        assert!(sub.is_dir());

        let removed_path = first.path().to_path_buf();
        drop(first);
        assert!(!removed_path.exists());
        assert!(second.path().is_dir());
    }

    #[test]
    fn temp_dir_uses_fallback_prefix_for_empty_label() {
        let dir = TestTempDir::new("").expect("create temp dir with empty prefix");
        let name = dir
            .path()
            .file_name()
            .and_then(|value| value.to_str())
            .expect("utf-8 directory name");
        assert!(name.starts_with("vmux-test-"));
    }

    #[test]
    fn temp_dir_plugin_ties_directory_lifetime_to_app() {
        let harness = crate::TestApp::default().with_plugin(TempDirPlugin::new("vmux-plugin-dir"));
        let path = harness
            .assert_resource::<TempDirEnvironment>()
            .path()
            .to_path_buf();
        assert!(path.is_dir());
        drop(harness);
        assert!(!path.exists());
    }
}
