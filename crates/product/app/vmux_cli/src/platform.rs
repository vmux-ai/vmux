#[cfg(feature = "runtime")]
use std::env;
#[cfg(feature = "runtime")]
use std::fs::OpenOptions;
#[cfg(feature = "runtime")]
use std::io::{self, Read};
#[cfg(feature = "runtime")]
use std::path::{Path, PathBuf};

#[cfg(feature = "runtime")]
use bevy_ecs::prelude::Resource;
#[cfg(feature = "runtime")]
use vmux_path::{AtomicPublication, FileUrl};

#[cfg(all(feature = "runtime", target_os = "linux"))]
pub(crate) use linux::PlatformCliPlugin;
#[cfg(all(feature = "runtime", target_os = "macos"))]
pub(crate) use macos::PlatformCliPlugin;
#[cfg(all(
    feature = "runtime",
    not(any(target_os = "macos", target_os = "linux", target_os = "windows"))
))]
pub(crate) use other::PlatformCliPlugin;
#[cfg(all(feature = "runtime", target_os = "windows"))]
pub(crate) use windows::PlatformCliPlugin;

#[cfg(all(feature = "runtime", target_os = "linux"))]
mod linux;
#[cfg(all(feature = "runtime", target_os = "macos"))]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod other;
#[cfg(all(unix, feature = "runtime"))]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(feature = "runtime")]
pub(crate) const MAX_INPUT_BYTES: u64 = 16 * 1024 * 1024;

#[cfg(feature = "runtime")]
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct CliEnvConfig {
    pub anchor: Option<String>,
    pub shell: Option<String>,
    pub desktop_app: Option<String>,
    pub local_app_data: Option<String>,
    pub flag_overrides_raw: Option<String>,
}

#[cfg(feature = "runtime")]
pub(crate) struct ProcessCliEnv;

#[cfg(feature = "runtime")]
impl From<ProcessCliEnv> for CliEnvConfig {
    fn from(_: ProcessCliEnv) -> Self {
        let mut config = Self::default();
        for (key, value) in env::vars() {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                continue;
            }
            if key == vmux_flag::ENV_VAR {
                config.flag_overrides_raw = Some(value);
            } else {
                match key.as_str() {
                    "VMUX_ANCHOR" => config.anchor = Some(trimmed.to_string()),
                    "SHELL" => config.shell = Some(trimmed.to_string()),
                    "VMUX_DESKTOP_APP" => config.desktop_app = Some(trimmed.to_string()),
                    "LOCALAPPDATA" => config.local_app_data = Some(trimmed.to_string()),
                    _ => {}
                }
            }
        }
        config
    }
}

pub(crate) struct InteractiveSelection(pub(crate) Option<Result<String, String>>);

#[cfg(all(unix, not(feature = "runtime")))]
impl From<(&str, &[String])> for InteractiveSelection {
    fn from(_: (&str, &[String])) -> Self {
        Self(None)
    }
}

#[cfg(feature = "runtime")]
pub(crate) struct NonblockingReadFlags(pub(crate) ());

#[cfg(feature = "runtime")]
pub(crate) struct BoundedText(pub(crate) String);

#[cfg(feature = "runtime")]
impl<R: Read> TryFrom<(R, &str)> for BoundedText {
    type Error = String;

    fn try_from((reader, label): (R, &str)) -> Result<Self, Self::Error> {
        let mut bytes = Vec::new();
        reader
            .take(MAX_INPUT_BYTES.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|error| format!("cannot read {label}: {error}"))?;
        if bytes.len() as u64 > MAX_INPUT_BYTES {
            return Err(format!(
                "cannot read {label}: exceeds maximum size of {MAX_INPUT_BYTES} bytes"
            ));
        }
        String::from_utf8(bytes)
            .map(Self)
            .map_err(|error| format!("cannot read {label}: {error}"))
    }
}

#[cfg(feature = "runtime")]
pub(crate) struct ReadTextFile(pub(crate) String);

#[cfg(feature = "runtime")]
impl TryFrom<&str> for ReadTextFile {
    type Error = String;

    fn try_from(path: &str) -> Result<Self, Self::Error> {
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = NonblockingReadFlags::from(&mut options);
        let file = options
            .open(path)
            .map_err(|error| format!("cannot read {path}: {error}"))?;
        let metadata = file
            .metadata()
            .map_err(|error| format!("cannot read {path}: {error}"))?;
        if !metadata.file_type().is_file() {
            return Err(format!("cannot read {path}: not a regular file"));
        }
        if metadata.len() > MAX_INPUT_BYTES {
            return Err(format!(
                "cannot read {path}: exceeds maximum size of {MAX_INPUT_BYTES} bytes"
            ));
        }
        BoundedText::try_from((file, path)).map(|text| Self(text.0))
    }
}

#[cfg(feature = "runtime")]
pub(crate) struct ReadStdinText(pub(crate) String);

#[cfg(feature = "runtime")]
impl TryFrom<()> for ReadStdinText {
    type Error = String;

    fn try_from((): ()) -> Result<Self, Self::Error> {
        BoundedText::try_from((io::stdin(), "stdin")).map(|text| Self(text.0))
    }
}

#[cfg(feature = "runtime")]
pub(crate) struct AbsoluteCliPath(pub(crate) String);

#[cfg(feature = "runtime")]
impl TryFrom<&str> for AbsoluteCliPath {
    type Error = String;

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(Self(String::new()));
        }
        if let Ok(url) = FileUrl::try_from(trimmed) {
            let path =
                PathBuf::try_from(url).map_err(|()| format!("invalid file URL: {trimmed}"))?;
            return Ok(Self(path.to_string_lossy().into_owned()));
        }
        if Path::new(trimmed).is_absolute() {
            return Ok(Self(trimmed.to_string()));
        }
        let cwd = env::current_dir()
            .map_err(|error| format!("cannot resolve current directory: {error}"))?;
        Ok(Self(cwd.join(trimmed).to_string_lossy().into_owned()))
    }
}

#[cfg(feature = "runtime")]
pub(crate) struct SavedImagePath(pub(crate) String);

#[cfg(feature = "runtime")]
impl TryFrom<(&Path, &[u8])> for SavedImagePath {
    type Error = String;

    fn try_from((path, bytes): (&Path, &[u8])) -> Result<Self, Self::Error> {
        AtomicPublication::from((path, bytes))
            .result
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        Ok(Self(path.to_string_lossy().into_owned()))
    }
}

#[cfg(all(test, feature = "runtime"))]
mod tests {
    #[cfg(unix)]
    use std::ffi::CString;
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs as unix_fs;

    use super::*;

    #[test]
    fn absolute_path_decodes_file_urls_and_resolves_relative_paths() {
        assert_eq!(
            AbsoluteCliPath::try_from("file:///work/repo/main.rs")
                .unwrap()
                .0,
            "/work/repo/main.rs"
        );
        assert_eq!(
            AbsoluteCliPath::try_from("file:///work/my%20file.rs#L10")
                .unwrap()
                .0,
            "/work/my file.rs"
        );
        assert_eq!(
            AbsoluteCliPath::try_from("/already/absolute.rs").unwrap().0,
            "/already/absolute.rs"
        );
        let relative = AbsoluteCliPath::try_from("Cargo.toml").unwrap().0;
        assert!(Path::new(&relative).is_absolute());
        assert!(relative.ends_with("Cargo.toml"));
    }

    #[test]
    fn read_bounded_and_read_file_enforce_size_limit_and_regular_files() {
        let dir = vmux_test::TempDir::new("vmux-cli-platform").unwrap();
        let file = dir.path().join("note.md");
        fs::write(&file, "hello").unwrap();
        assert_eq!(
            ReadTextFile::try_from(file.to_str().unwrap()).unwrap().0,
            "hello"
        );

        let oversized = vec![b'x'; MAX_INPUT_BYTES as usize + 1];
        assert!(BoundedText::try_from((oversized.as_slice(), "stdin")).is_err());

        let big_file = dir.path().join("big.md");
        fs::write(&big_file, &oversized).unwrap();
        assert!(ReadTextFile::try_from(big_file.to_str().unwrap()).is_err());

        #[cfg(unix)]
        {
            let fifo = dir.path().join("pipe.md");
            let name = CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
            assert!(ReadTextFile::try_from(fifo.to_str().unwrap()).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn save_image_writes_atomically_without_clobbering_symlink_target() {
        let dir = vmux_test::TempDir::new("vmux-cli-platform").unwrap();
        let sentinel = dir.path().join("sentinel.png");
        fs::write(&sentinel, b"original").unwrap();
        let out = dir.path().join("nested").join("shot.png");
        fs::create_dir_all(out.parent().unwrap()).unwrap();
        unix_fs::symlink(&sentinel, &out).unwrap();

        let saved = SavedImagePath::try_from((out.as_path(), b"new-image".as_slice()))
            .unwrap()
            .0;
        assert_eq!(saved, out.to_string_lossy());
        assert_eq!(fs::read(&out).unwrap(), b"new-image");
        assert_eq!(fs::read(&sentinel).unwrap(), b"original");
    }
}
