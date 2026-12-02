use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};

use vmux_setting::{AcpAgentConfig, AppSettings};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConfiguredAgent {
    pub id: String,
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub installed: bool,
}

pub(crate) struct WorkspaceProbe;

impl WorkspaceProbe {
    pub(crate) fn git_branch(workspace: &Path) -> Option<String> {
        let mut current = Some(workspace);
        while let Some(dir) = current {
            let git_entry = dir.join(".git");
            if git_entry.is_dir() {
                return Self::read_head(&git_entry.join("HEAD"));
            }
            if git_entry.is_file() {
                if let Ok(content) = fs::read_to_string(&git_entry)
                    && let Some(raw) = content.trim().strip_prefix("gitdir:")
                {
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
            current = dir.parent();
        }
        None
    }

    pub(crate) fn load_agents() -> Vec<ConfiguredAgent> {
        let settings_path = vmux_ecs::profile::ProfilePaths::current().settings();
        let settings = fs::read_to_string(&settings_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<AppSettings>(&raw).ok())
            .unwrap_or_default();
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
        let content = fs::read_to_string(head_path).ok()?;
        let line = content.trim();
        if let Some(reference) = line.strip_prefix("ref: refs/heads/") {
            return Some(reference.to_string());
        }
        if let Some(reference) = line.strip_prefix("ref: ") {
            return Some(reference.to_string());
        }
        if line.len() >= 7 {
            return Some(line[..7].to_string());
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
