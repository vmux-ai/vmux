use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use vmux_setting::{AcpAgentConfig, AppSettings};

use crate::start_tui::state::ConfiguredAgent;

pub(crate) struct WorkspaceProbe;

impl WorkspaceProbe {
    pub(crate) fn git_branch(workspace: &Path) -> Option<String> {
        let mut current = Some(workspace);
        while let Some(dir) = current {
            let git_entry = dir.join(".git");
            if let Ok(meta) = fs::symlink_metadata(&git_entry) {
                if meta.is_dir() {
                    return Self::read_head(&git_entry.join("HEAD"));
                }
                if meta.file_type().is_file() {
                    let mut options = OpenOptions::new();
                    options.read(true);
                    #[cfg(unix)]
                    options.custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC);
                    let file = options.open(&git_entry).ok()?;
                    if !file.metadata().ok()?.file_type().is_file() {
                        return None;
                    }
                    let mut bytes = Vec::new();
                    file.take(4097).read_to_end(&mut bytes).ok()?;
                    if bytes.len() > 4096 {
                        return None;
                    }
                    let content = String::from_utf8(bytes).ok()?;
                    if let Some(raw) = content.trim().strip_prefix("gitdir:") {
                        let trimmed = raw.trim();
                        let git_dir = if Path::new(trimmed).is_absolute() {
                            PathBuf::from(trimmed)
                        } else {
                            dir.join(trimmed)
                        };
                        return Self::read_head(&git_dir.join("HEAD"));
                    }
                    return None;
                }
            }
            current = dir.parent();
        }
        None
    }

    pub(crate) fn load_agents() -> Vec<ConfiguredAgent> {
        const MAX_SETTINGS_BYTES: u64 = 4 * 1024 * 1024;
        let settings_path = vmux_ecs::profile::ProfilePaths::current().settings();
        let defaults = AppSettings::default();
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC);
        let settings = options
            .open(&settings_path)
            .ok()
            .filter(|file| {
                file.metadata().is_ok_and(|meta| {
                    meta.file_type().is_file() && meta.len() <= MAX_SETTINGS_BYTES
                })
            })
            .and_then(|file| {
                let mut bytes = Vec::new();
                file.take(MAX_SETTINGS_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .ok()?;
                (bytes.len() as u64 <= MAX_SETTINGS_BYTES)
                    .then(|| String::from_utf8(bytes).ok())
                    .flatten()
            })
            .and_then(|raw| AppSettings::parse_with_defaults(&raw, &defaults).ok())
            .unwrap_or(defaults);
        let configs: Vec<AcpAgentConfig> = if settings.agent.acp.is_empty() {
            AppSettings::default().agent.acp
        } else {
            settings.agent.acp
        };
        configs
            .into_iter()
            .map(|config| {
                let installed = Self::command_available(&config.command);
                ConfiguredAgent {
                    id: config.id,
                    name: config.name,
                    command: config.command,
                    args: config.args,
                    env: config.env,
                    installed,
                }
            })
            .collect()
    }

    pub(crate) fn list_files(root: &Path, query: &str, limit: usize) -> Vec<String> {
        if limit == 0 || !root.is_dir() {
            return Vec::new();
        }
        let needle = query.trim().to_ascii_lowercase();
        let mut results = Vec::new();
        let mut queue = VecDeque::new();
        queue.push_back((root.to_path_buf(), 0usize));
        let mut visited = 0usize;
        while let Some((dir, depth)) = queue.pop_front() {
            if visited >= 256 || results.len() >= limit {
                break;
            }
            visited += 1;
            let Ok(read_dir) = fs::read_dir(&dir) else {
                continue;
            };
            let mut entries: Vec<PathBuf> = read_dir.flatten().map(|entry| entry.path()).collect();
            entries.sort();
            for path in entries {
                let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
                    continue;
                };
                if Self::should_skip_entry(name) {
                    continue;
                }
                let Ok(metadata) = fs::symlink_metadata(&path) else {
                    continue;
                };
                if metadata.file_type().is_symlink() {
                    continue;
                }
                let relative = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                if metadata.is_dir() {
                    if depth < 4 {
                        queue.push_back((path, depth + 1));
                    }
                    continue;
                }
                if needle.is_empty() || relative.to_ascii_lowercase().contains(&needle) {
                    results.push(relative);
                    if results.len() >= limit {
                        break;
                    }
                }
            }
        }
        results
    }

    fn read_head(head_path: &Path) -> Option<String> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC);
        let file = options.open(head_path).ok()?;
        if !file.metadata().ok()?.file_type().is_file() {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(4097).read_to_end(&mut bytes).ok()?;
        if bytes.len() > 4096 {
            return None;
        }
        let content = String::from_utf8(bytes).ok()?;
        let line = content.trim();
        if let Some(reference) = line.strip_prefix("ref: refs/heads/") {
            return Some(reference.to_string());
        }
        if let Some(reference) = line.strip_prefix("ref: ") {
            return Some(reference.to_string());
        }
        let short: String = line.chars().take(7).collect();
        if short.chars().count() == 7 {
            return Some(short);
        }
        None
    }

    fn command_available(command: &str) -> bool {
        let trimmed = command.trim();
        if trimmed.is_empty() {
            return false;
        }
        let candidate = Path::new(trimmed);
        if candidate.components().count() > 1 {
            return candidate.is_file();
        }
        let Some(paths) = std::env::var_os("PATH") else {
            return false;
        };
        std::env::split_paths(&paths).any(|dir| dir.join(trimmed).is_file())
    }

    fn should_skip_entry(name: &str) -> bool {
        matches!(
            name,
            ".git" | "target" | "node_modules" | ".vmux" | ".next" | "dist" | "build"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_branch_rejects_oversized_head() {
        let temp = tempfile::tempdir().unwrap();
        let git_dir = temp.path().join(".git");
        fs::create_dir_all(&git_dir).unwrap();
        fs::write(
            git_dir.join("HEAD"),
            format!("ref: refs/heads/{}", "a".repeat(5000)),
        )
        .unwrap();
        assert_eq!(WorkspaceProbe::git_branch(temp.path()), None);
    }

    #[cfg(unix)]
    #[test]
    fn git_branch_does_not_block_on_fifo_head() {
        let temp = tempfile::tempdir().unwrap();
        let git_dir = temp.path().join(".git");
        fs::create_dir_all(&git_dir).unwrap();
        let head = git_dir.join("HEAD");
        let c_head = std::ffi::CString::new(head.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_head.as_ptr(), 0o600) }, 0);
        assert_eq!(WorkspaceProbe::git_branch(temp.path()), None);
    }
}
