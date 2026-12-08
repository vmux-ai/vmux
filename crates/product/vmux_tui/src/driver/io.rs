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
    pub(crate) fn read_to_string(path: &Path) -> Option<String> {
        fs::read_to_string(path).ok()
    }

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
        let pwd = unsafe { libc::getpwuid(libc::getuid()) };
        if pwd.is_null() {
            return None;
        }
        let raw = unsafe { (*pwd).pw_shell };
        if raw.is_null() {
            return None;
        }
        let text = unsafe { std::ffi::CStr::from_ptr(raw) }
            .to_str()
            .ok()?
            .trim();
        if text.is_empty() {
            None
        } else {
            Some(text.to_owned())
        }
    }

    #[cfg(feature = "runtime")]
    pub(crate) fn is_macos_dark_mode() -> bool {
        #[cfg(target_os = "macos")]
        {
            let plist = Self::home_dir().join("Library/Preferences/.GlobalPreferences.plist");
            match fs::read(plist) {
                Ok(bytes) => bytes
                    .windows(b"AppleInterfaceStyle".len())
                    .any(|window| window == b"AppleInterfaceStyle"),
                Err(_) => true,
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            true
        }
    }

    #[cfg(feature = "runtime")]
    pub(crate) fn load_store_spaces(path: &Path) -> Vec<crate::world::SeedSpace> {
        let Some(contents) = Self::read_to_string(path) else {
            return Vec::new();
        };
        Self::parse_store_spaces(&contents)
    }

    #[cfg(feature = "runtime")]
    pub(crate) fn parse_store_spaces(source: &str) -> Vec<crate::world::SeedSpace> {
        let mut spaces = Vec::new();
        let mut in_components = false;
        let mut is_space = false;
        let mut space_id = None::<String>;
        let mut name = None::<String>;
        let mut order = None::<u32>;
        let mut last_activated = 0i64;
        for line in source.lines() {
            let trimmed = line.trim();
            if trimmed == "components: {" {
                in_components = true;
                is_space = false;
                space_id = None;
                name = None;
                order = None;
                last_activated = 0;
                continue;
            }
            if !in_components {
                continue;
            }
            if trimmed == "}," {
                if is_space && let Some(id) = space_id.take() {
                    let display = name.take().unwrap_or_else(|| id.clone());
                    spaces.push(crate::world::SeedSpace {
                        id,
                        name: display,
                        order: order.unwrap_or(spaces.len() as u32),
                        last_activated,
                    });
                }
                in_components = false;
                continue;
            }
            if trimmed.starts_with("\"vmux_desktop::space::Space\":") {
                is_space = true;
            } else if let Some(rest) = trimmed.strip_prefix("\"vmux_desktop::space::SpaceId\": (\"")
                && let Some((value, _)) = rest.split_once('"')
            {
                space_id = Some(value.to_owned());
            } else if let Some(rest) = trimmed.strip_prefix("\"bevy_ecs::name::Name\": \"")
                && let Some((value, _)) = rest.split_once('"')
            {
                name = Some(value.to_owned());
            } else if let Some(rest) = trimmed.strip_prefix("\"vmux_ecs::Order\": (")
                && let Some((value, _)) = rest.split_once(')')
            {
                order = value.trim().parse().ok();
            } else if let Some(rest) = trimmed.strip_prefix("\"vmux_history::LastActivatedAt\": (")
                && let Some((value, _)) = rest.split_once(')')
            {
                last_activated = value.trim().parse().unwrap_or(0);
            }
        }
        spaces.sort_by_key(|space| space.order);
        spaces
    }
}
