#[cfg(feature = "runtime")]
use std::fs;
#[cfg(feature = "runtime")]
use std::io;
#[cfg(all(feature = "runtime", unix))]
use std::os::unix::fs::OpenOptionsExt;
#[cfg(feature = "runtime")]
use std::path::{Path, PathBuf};

#[cfg(feature = "runtime")]
use crate::render::SanitizedTerminalText;

#[cfg(feature = "runtime")]
pub(crate) struct TuiFs;

#[cfg(feature = "runtime")]
impl TuiFs {
    pub(crate) fn ensure_dir(path: &Path) {
        let _ = fs::create_dir_all(path);
    }

    pub(crate) fn remove_dir(path: &Path) {
        let _ = fs::remove_dir_all(path);
    }

    #[cfg(feature = "runtime")]
    pub(crate) fn home_dir() -> PathBuf {
        std::env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"))
    }

    #[cfg(feature = "runtime")]
    pub(crate) fn is_dir(path: &Path) -> bool {
        fs::metadata(path).is_ok_and(|meta| meta.is_dir())
    }

    #[cfg(feature = "runtime")]
    pub(crate) fn list_dir(path: &Path, show_hidden: bool) -> Vec<(String, PathBuf, bool)> {
        let Ok(read_dir) = fs::read_dir(path) else {
            return Vec::new();
        };
        let mut entries = Vec::new();
        for entry in read_dir.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !show_hidden && name.starts_with('.') {
                continue;
            }
            let entry_path = entry.path();
            let is_dir = fs::metadata(&entry_path).is_ok_and(|meta| meta.is_dir());
            entries.push((name, entry_path, is_dir));
            if entries.len() >= 512 {
                break;
            }
        }
        entries.sort_by(|a, b| {
            b.2.cmp(&a.2)
                .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
        });
        entries
    }

    #[cfg(feature = "runtime")]
    pub(crate) fn read_preview(path: &Path, max_lines: usize) -> Vec<String> {
        let mut options = fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC);
        #[cfg(not(unix))]
        if !fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file()) {
            return vec!["(special file)".to_owned()];
        }
        let Ok(mut file) = options.open(path) else {
            return vec!["(unreadable)".to_owned()];
        };
        let Ok(meta) = file.metadata() else {
            return vec!["(unreadable)".to_owned()];
        };
        if !meta.file_type().is_file() {
            return vec!["(special file)".to_owned()];
        }
        let mut buf = vec![0u8; 8192];
        let count = io::Read::read(&mut file, &mut buf).unwrap_or(0);
        buf.truncate(count);
        if buf.is_empty() {
            return vec!["(empty file)".to_owned()];
        }
        if buf.contains(&0) {
            return vec![format!("(binary file · {} bytes)", meta.len())];
        }
        String::from_utf8_lossy(&buf)
            .lines()
            .take(max_lines)
            .map(|line| SanitizedTerminalText(line).clean())
            .collect()
    }

    #[cfg(feature = "runtime")]
    pub(crate) fn login_shell() -> Option<String> {
        let uid = unsafe { libc::getuid() };
        let mut capacity = 1024usize;
        while capacity <= 64 * 1024 {
            let mut pwd = std::mem::MaybeUninit::<libc::passwd>::zeroed();
            let mut result = std::ptr::null_mut();
            let mut buf = vec![0u8; capacity];
            let rc = loop {
                let rc = unsafe {
                    libc::getpwuid_r(
                        uid,
                        pwd.as_mut_ptr(),
                        buf.as_mut_ptr().cast(),
                        buf.len(),
                        &mut result,
                    )
                };
                if rc != libc::EINTR {
                    break rc;
                }
            };
            if rc == libc::ERANGE {
                capacity *= 2;
                continue;
            }
            if rc != 0 || result.is_null() {
                return None;
            }
            let pwd = unsafe { pwd.assume_init() };
            if pwd.pw_shell.is_null() {
                return None;
            }
            let text = unsafe { std::ffi::CStr::from_ptr(pwd.pw_shell) }
                .to_str()
                .ok()?
                .trim();
            return (!text.is_empty()).then(|| text.to_owned());
        }
        None
    }

    #[cfg(feature = "runtime")]
    pub(crate) fn is_macos_dark_mode() -> bool {
        #[cfg(target_os = "macos")]
        {
            const MAX_PLIST_BYTES: u64 = 1024 * 1024;
            let plist = Self::home_dir().join("Library/Preferences/.GlobalPreferences.plist");
            let mut options = fs::OpenOptions::new();
            options.read(true);
            options.custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC);
            let Ok(file) = options.open(plist) else {
                return true;
            };
            if !file
                .metadata()
                .is_ok_and(|meta| meta.file_type().is_file() && meta.len() <= MAX_PLIST_BYTES)
            {
                return true;
            }
            let mut bytes = Vec::new();
            if io::Read::read_to_end(&mut io::Read::take(file, MAX_PLIST_BYTES + 1), &mut bytes)
                .is_err()
                || bytes.len() as u64 > MAX_PLIST_BYTES
            {
                return true;
            }
            bytes
                .windows(b"AppleInterfaceStyle".len())
                .any(|window| window == b"AppleInterfaceStyle")
        }
        #[cfg(not(target_os = "macos"))]
        {
            true
        }
    }
}
