#[cfg(feature = "runtime")]
use std::collections::VecDeque;
#[cfg(feature = "runtime")]
use std::fs;
#[cfg(feature = "runtime")]
use std::io;
#[cfg(all(feature = "runtime", unix))]
use std::os::unix::fs::OpenOptionsExt;
#[cfg(feature = "runtime")]
use std::path::{Path, PathBuf};
#[cfg(feature = "runtime")]
use std::process::Command;

#[cfg(feature = "runtime")]
use vmux_acp::{AcpAgentConfig, AgentSettings};
#[cfg(feature = "runtime")]
use vmux_feature::settings::SettingsSection;

#[cfg(feature = "runtime")]
use crate::render::SanitizedTerminalText;
#[cfg(feature = "runtime")]
use crate::start_tui::state::ConfiguredAgent;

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

    pub(crate) fn home_dir() -> PathBuf {
        std::env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"))
    }

    pub(crate) fn is_dir(path: &Path) -> bool {
        fs::metadata(path).is_ok_and(|meta| meta.is_dir())
    }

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

    pub(crate) fn plist_has_dark_style(bytes: &[u8]) -> bool {
        const KEY: &[u8] = b"AppleInterfaceStyle";
        bytes.windows(KEY.len()).enumerate().any(|(idx, window)| {
            if window != KEY {
                return false;
            }
            let tail = &bytes[idx + KEY.len()..];
            tail.starts_with(b"\x54Dark")
                || tail
                    .first()
                    .is_none_or(|next| !next.is_ascii_alphanumeric())
        })
    }

    pub(crate) fn git_branch(workspace: &Path) -> Option<String> {
        let mut current = Some(workspace);
        let mut head_path = None;
        while let Some(dir) = current {
            let git_entry = dir.join(".git");
            if let Ok(meta) = fs::symlink_metadata(&git_entry) {
                if meta.is_dir() {
                    head_path = Some(git_entry.join("HEAD"));
                    break;
                }
                if meta.file_type().is_file() {
                    let content =
                        vmux_path::BoundedFile::read_regular_to_string(&git_entry, 4096).ok()?;
                    let raw = content.trim().strip_prefix("gitdir:")?.trim();
                    let git_dir = if Path::new(raw).is_absolute() {
                        PathBuf::from(raw)
                    } else {
                        dir.join(raw)
                    };
                    head_path = Some(git_dir.join("HEAD"));
                    break;
                }
                return None;
            }
            current = dir.parent();
        }
        let head_path = head_path?;
        let content =
            vmux_path::BoundedFile::read_following_symlinks_to_string(&head_path, 4096).ok()?;
        let line = content.trim();
        if let Some(reference) = line.strip_prefix("ref: refs/heads/") {
            return Some(reference.to_string());
        }
        if let Some(reference) = line.strip_prefix("ref: ") {
            return Some(reference.to_string());
        }
        let short: String = line.chars().take(7).collect();
        (short.chars().count() == 7).then_some(short)
    }

    pub(crate) fn load_agents() -> Vec<ConfiguredAgent> {
        const MAX_SETTINGS_BYTES: u64 = 4 * 1024 * 1024;
        let settings_path = vmux_ecs::profile::ProfilePaths::current().settings();
        let settings = vmux_path::BoundedFile::read_following_symlinks_to_string(
            &settings_path,
            MAX_SETTINGS_BYTES,
        )
        .ok()
        .map(|raw| AgentSettings::from_ron(&raw))
        .unwrap_or_default();
        let configs: Vec<AcpAgentConfig> = if settings.acp.is_empty() {
            AgentSettings::default().acp
        } else {
            settings.acp
        };
        configs
            .into_iter()
            .map(|config| {
                let trimmed = config.command.trim();
                let installed =
                    !trimmed.is_empty() && vmux_path::Executable::find(trimmed).is_some();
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

    pub(crate) fn list_filtered_workspace_files(
        root: &Path,
        query: &str,
        limit: usize,
    ) -> Vec<String> {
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
                if matches!(
                    name,
                    ".git" | "target" | "node_modules" | ".vmux" | ".next" | "dist" | "build"
                ) {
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

    pub(crate) fn list_workspace_files(root: &Path, ext_filter: Option<&str>) -> Vec<String> {
        let mut results = Vec::new();
        let mut stack = vec![(root.to_path_buf(), 0usize)];
        while let Some((dir, depth)) = stack.pop() {
            if depth > 4 || results.len() >= 200 {
                continue;
            }
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                if results.len() >= 200 {
                    break;
                }
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') && name != ".github" && name != ".vmux" {
                    continue;
                }
                if matches!(name.as_str(), "target" | "node_modules" | ".git") {
                    continue;
                }
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if kind.is_dir() {
                    stack.push((path, depth + 1));
                } else if kind.is_file() {
                    if let Some(ext) = ext_filter
                        && path.extension().and_then(|s| s.to_str()) != Some(ext)
                    {
                        continue;
                    }
                    if let Ok(rel) = path.strip_prefix(root) {
                        results.push(rel.to_string_lossy().replace('\\', "/"));
                    }
                }
            }
        }
        results.sort();
        results
    }

    pub(crate) fn validate_pipe_target(path: &Path) -> Result<(), String> {
        if let Ok(meta) = fs::symlink_metadata(path)
            && !meta.file_type().is_file()
            && !meta.file_type().is_symlink()
        {
            return Err(format!(
                "pipe-pane destination is not a regular file: {}",
                path.display()
            ));
        }
        let mut options = fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NONBLOCK);
        let file = options
            .open(path)
            .map_err(|error| format!("cannot open pipe-pane target {}: {error}", path.display()))?;
        let meta = file.metadata().map_err(|error| {
            format!(
                "cannot inspect pipe-pane target {}: {error}",
                path.display()
            )
        })?;
        if !meta.file_type().is_file() {
            return Err(format!(
                "pipe-pane destination is not a regular file: {}",
                path.display()
            ));
        }
        Ok(())
    }

    pub(crate) fn list_docker_containers() -> Result<Vec<(String, String, String, String)>, String>
    {
        let mut command = Command::new("docker");
        command.args([
            "ps",
            "-a",
            "--format",
            "{{.ID}}\t{{.Names}}\t{{.Image}}\t{{.Status}}",
        ]);
        let output = vmux_job::process::BoundedProcess::run_output(
            command,
            std::time::Duration::from_secs(5),
            512 * 1024,
        )
        .map_err(|error| format!("docker unavailable: {error}"))?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(if err.is_empty() {
                "docker daemon not running".to_string()
            } else {
                err
            });
        }
        let mut rows = Vec::new();
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() >= 4 {
                rows.push((
                    parts[0].to_string(),
                    parts[1].to_string(),
                    parts[2].to_string(),
                    parts[3].to_string(),
                ));
            }
        }
        Ok(rows)
    }

    pub(crate) fn docker_container_logs(id: &str) -> String {
        let mut command = Command::new("docker");
        command.args(["logs", "--tail", "80", id]);
        match vmux_job::process::BoundedProcess::run_output(
            command,
            std::time::Duration::from_secs(5),
            512 * 1024,
        ) {
            Ok(out) => {
                let mut combined = String::from_utf8_lossy(&out.stdout).into_owned();
                let stderr = String::from_utf8_lossy(&out.stderr);
                if !stderr.trim().is_empty() {
                    if !combined.is_empty() {
                        combined.push('\n');
                    }
                    combined.push_str(&stderr);
                }
                combined
            }
            Err(error) => format!("failed to read logs: {error}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::TuiFs;

    #[test]
    fn auto_light_mode_plist_key_does_not_falsely_report_dark() {
        assert!(!TuiFs::plist_has_dark_style(
            b"bplist00\x5f\x10\x28AppleInterfaceStyleSwitchesAutomatically\x09"
        ));
        assert!(TuiFs::plist_has_dark_style(
            b"<key>AppleInterfaceStyle</key><string>Dark</string>"
        ));
        assert!(TuiFs::plist_has_dark_style(
            b"bplist00\x5f\x10\x13AppleInterfaceStyle\x54Dark"
        ));
    }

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
        assert_eq!(TuiFs::git_branch(temp.path()), None);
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
        assert_eq!(TuiFs::git_branch(temp.path()), None);
    }
}
