#[cfg(feature = "runtime")]
use std::fs::OpenOptions;
#[cfg(feature = "runtime")]
use std::io::{self, Read};
#[cfg(feature = "runtime")]
use std::path::Path;

#[cfg(target_os = "linux")]
pub(crate) use linux::Platform;
#[cfg(target_os = "macos")]
pub(crate) use macos::Platform;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) use other::Platform;
#[cfg(target_os = "windows")]
pub(crate) use windows::Platform;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod other;
#[cfg(all(unix, feature = "runtime"))]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(feature = "runtime")]
#[derive(bevy_ecs::prelude::Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct CliEnvConfig {
    pub anchor: Option<String>,
    pub shell: Option<String>,
    pub desktop_app: Option<String>,
    pub local_app_data: Option<String>,
    pub flag_overrides_raw: Option<String>,
}

pub(crate) trait CliPlatform {
    #[cfg(feature = "runtime")]
    const MAX_INPUT_BYTES: u64 = 16 * 1024 * 1024;

    fn select_interactive(label: &str, values: &[String]) -> Option<Result<String, String>>;

    #[cfg(feature = "runtime")]
    fn apply_nonblocking_read_flags(options: &mut OpenOptions);

    #[cfg(feature = "runtime")]
    fn open_app(env: &CliEnvConfig) -> io::Result<()>;

    #[cfg(feature = "runtime")]
    fn read_env_config() -> CliEnvConfig {
        let mut config = CliEnvConfig::default();
        for (key, value) in std::env::vars() {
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

    #[cfg(feature = "runtime")]
    fn read_bounded<R: Read>(reader: R, label: &str) -> Result<String, String> {
        let mut bytes = Vec::new();
        reader
            .take(Self::MAX_INPUT_BYTES.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|error| format!("cannot read {label}: {error}"))?;
        if bytes.len() as u64 > Self::MAX_INPUT_BYTES {
            return Err(format!(
                "cannot read {label}: exceeds maximum size of {} bytes",
                Self::MAX_INPUT_BYTES
            ));
        }
        String::from_utf8(bytes).map_err(|error| format!("cannot read {label}: {error}"))
    }

    #[cfg(feature = "runtime")]
    fn read_file(path: &str) -> Result<String, String> {
        let mut options = OpenOptions::new();
        options.read(true);
        Self::apply_nonblocking_read_flags(&mut options);
        let file = options
            .open(path)
            .map_err(|error| format!("cannot read {path}: {error}"))?;
        let metadata = file
            .metadata()
            .map_err(|error| format!("cannot read {path}: {error}"))?;
        if !metadata.file_type().is_file() {
            return Err(format!("cannot read {path}: not a regular file"));
        }
        if metadata.len() > Self::MAX_INPUT_BYTES {
            return Err(format!(
                "cannot read {path}: exceeds maximum size of {} bytes",
                Self::MAX_INPUT_BYTES
            ));
        }
        Self::read_bounded(file, path)
    }

    #[cfg(feature = "runtime")]
    fn read_stdin() -> Result<String, String> {
        Self::read_bounded(io::stdin(), "stdin")
    }

    #[cfg(feature = "runtime")]
    fn absolute_path(raw: &str) -> Result<String, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(String::new());
        }
        if let Some(url) = vmux_path::FileUrl::parse(trimmed) {
            let path = url
                .path()
                .ok_or_else(|| format!("invalid file URL: {trimmed}"))?;
            return Ok(path.to_string_lossy().into_owned());
        }
        if Path::new(trimmed).is_absolute() {
            return Ok(trimmed.to_string());
        }
        let cwd = std::env::current_dir()
            .map_err(|error| format!("cannot resolve current directory: {error}"))?;
        Ok(cwd.join(trimmed).to_string_lossy().into_owned())
    }

    #[cfg(feature = "runtime")]
    fn save_image(path: &Path, bytes: &[u8]) -> Result<String, String> {
        vmux_path::AtomicFile::write(path, bytes)
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        Ok(path.to_string_lossy().into_owned())
    }
}

#[cfg(all(test, feature = "runtime"))]
mod tests {
    use super::*;

    #[test]
    fn absolute_path_decodes_file_urls_and_resolves_relative_paths() {
        assert_eq!(
            Platform::absolute_path("file:///work/repo/main.rs").unwrap(),
            "/work/repo/main.rs"
        );
        assert_eq!(
            Platform::absolute_path("file:///work/my%20file.rs#L10").unwrap(),
            "/work/my file.rs"
        );
        assert_eq!(
            Platform::absolute_path("/already/absolute.rs").unwrap(),
            "/already/absolute.rs"
        );
        let relative = Platform::absolute_path("Cargo.toml").unwrap();
        assert!(Path::new(&relative).is_absolute());
        assert!(relative.ends_with("Cargo.toml"));
    }

    #[test]
    fn read_bounded_and_read_file_enforce_size_limit_and_regular_files() {
        let dir = vmux_test::TestTempDir::new("vmux-cli-platform").unwrap();
        let file = dir.path().join("note.md");
        std::fs::write(&file, "hello").unwrap();
        assert_eq!(
            Platform::read_file(file.to_str().unwrap()).unwrap(),
            "hello"
        );

        let oversized = vec![b'x'; Platform::MAX_INPUT_BYTES as usize + 1];
        assert!(Platform::read_bounded(oversized.as_slice(), "stdin").is_err());

        let big_file = dir.path().join("big.md");
        std::fs::write(&big_file, &oversized).unwrap();
        assert!(Platform::read_file(big_file.to_str().unwrap()).is_err());

        #[cfg(unix)]
        {
            let fifo = dir.path().join("pipe.md");
            let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
            assert!(Platform::read_file(fifo.to_str().unwrap()).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn save_image_writes_atomically_without_clobbering_symlink_target() {
        let dir = vmux_test::TestTempDir::new("vmux-cli-platform").unwrap();
        let sentinel = dir.path().join("sentinel.png");
        std::fs::write(&sentinel, b"original").unwrap();
        let out = dir.path().join("nested").join("shot.png");
        std::fs::create_dir_all(out.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&sentinel, &out).unwrap();

        let saved = Platform::save_image(&out, b"new-image").unwrap();
        assert_eq!(saved, out.to_string_lossy());
        assert_eq!(std::fs::read(&out).unwrap(), b"new-image");
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"original");
    }
}
