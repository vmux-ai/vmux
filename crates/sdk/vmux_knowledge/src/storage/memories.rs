use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::agent_config::AgentEnvConfig;
use super::vault::MarkdownPath;

pub struct MemoriesDir(pub(super) PathBuf);

impl MemoriesDir {
    const MAX_MEMORY_BYTES: u64 = 256 * 1024;
    const MAX_TOTAL_BYTES: usize = 2 * 1024 * 1024;
}

impl From<MemoriesDir> for PathBuf {
    fn from(dir: MemoriesDir) -> Self {
        dir.0
    }
}

impl From<&MemoriesDir> for String {
    fn from(dir: &MemoriesDir) -> Self {
        let files = Vec::<PathBuf>::from(MarkdownTree(&dir.0));
        if files.is_empty() {
            return Self::new();
        }

        let mut prompt = Self::from(
            "vmux Knowledge memories are user-owned context migrated from local agents. Use them as background context. Explicit current instructions and repository guidance win, and memories are not a source for current external facts.\n",
        );
        let mut embedded = 0usize;
        for path in files {
            let remaining = MemoriesDir::MAX_TOTAL_BYTES.saturating_sub(embedded);
            if remaining == 0 {
                break;
            }
            let limit = (remaining as u64).min(MemoriesDir::MAX_MEMORY_BYTES);
            let Ok(body) = String::try_from(vmux_path::BoundedRegular(path.as_ref(), limit)) else {
                continue;
            };
            embedded += body.len();
            let label = path.strip_prefix(&dir.0).unwrap_or(&path).to_string_lossy();
            prompt.push_str("\n<vmux-knowledge-memory path=\"");
            prompt.push_str(&label);
            prompt.push_str("\">\n");
            prompt.push_str(&body);
            if !body.ends_with('\n') {
                prompt.push('\n');
            }
            prompt.push_str("</vmux-knowledge-memory>\n");
        }
        prompt
    }
}

#[derive(Clone, Copy)]
struct MarkdownTree<'a>(&'a Path);

impl From<MarkdownTree<'_>> for Vec<PathBuf> {
    fn from(tree: MarkdownTree<'_>) -> Self {
        let mut files = Vec::new();
        let mut stack = vec![tree.0.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(metadata) = fs::symlink_metadata(&dir) else {
                continue;
            };
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                continue;
            }
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                let Ok(file_type) = entry.file_type() else {
                    continue;
                };
                if file_type.is_symlink() {
                    continue;
                }
                let path = entry.path();
                if file_type.is_dir() {
                    stack.push(path);
                } else if file_type.is_file() && bool::from(MarkdownPath(&path)) {
                    files.push(path);
                }
            }
        }
        files.sort();
        files
    }
}

pub(super) struct ExternalMemories {
    pub(super) destination: PathBuf,
    pub(super) claude_projects: PathBuf,
    pub(super) codex_memories: PathBuf,
    pub(super) codex_extensions: PathBuf,
}

impl From<(PathBuf, &AgentEnvConfig)> for ExternalMemories {
    fn from((destination, env): (PathBuf, &AgentEnvConfig)) -> Self {
        let paths = vmux_profile::Paths::from(());
        let claude = vmux_profile::AgentConfigDirectory::from((
            &paths,
            env.claude_config_dir.clone(),
            ".claude",
        ))
        .0;
        let codex =
            vmux_profile::AgentConfigDirectory::from((&paths, env.codex_home.clone(), ".codex")).0;
        Self {
            destination,
            claude_projects: claude.join("projects"),
            codex_memories: codex.join("memories"),
            codex_extensions: codex.join("memories_extensions"),
        }
    }
}

impl TryFrom<&ExternalMemories> for usize {
    type Error = io::Error;

    fn try_from(memories: &ExternalMemories) -> io::Result<Self> {
        vmux_path::PrivateDirEnsured::try_from(memories.destination.as_ref()).map(|_| ())?;

        let mut imported = 0;
        let claude_destination = memories.destination.join("claude").join("projects");
        if let Ok(entries) = fs::read_dir(&memories.claude_projects) {
            for entry in entries.flatten() {
                let Ok(file_type) = entry.file_type() else {
                    continue;
                };
                if file_type.is_symlink() || !file_type.is_dir() {
                    continue;
                }
                imported += Self::try_from(MemoryTree {
                    source: entry.path().join("memory"),
                    destination: claude_destination.join(entry.file_name()),
                })?;
            }
        }
        imported += Self::try_from(MemoryTree {
            source: memories.codex_memories.clone(),
            destination: memories.destination.join("codex").join("local"),
        })?;
        imported += Self::try_from(MemoryTree {
            source: memories.codex_extensions.clone(),
            destination: memories.destination.join("codex").join("extensions"),
        })?;
        Ok(imported)
    }
}

struct MemoryTree {
    source: PathBuf,
    destination: PathBuf,
}

impl TryFrom<MemoryTree> for usize {
    type Error = io::Error;

    fn try_from(tree: MemoryTree) -> Result<Self, Self::Error> {
        const MAX_IMPORT_MEMORY_BYTES: u64 = 16 * 1024 * 1024;
        let mut imported = 0;
        for file in Vec::<PathBuf>::from(MarkdownTree(&tree.source)) {
            let Ok(relative) = file.strip_prefix(&tree.source) else {
                continue;
            };
            let destination = tree.destination.join(relative);
            let Some(parent) = destination.parent() else {
                continue;
            };
            fs::create_dir_all(parent)?;
            let mut output = match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&destination)
            {
                Ok(output) => output,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            };
            let write_result = Vec::<u8>::try_from(vmux_path::BoundedRegular(
                (tree.source.join(relative)).as_ref(),
                MAX_IMPORT_MEMORY_BYTES,
            ))
            .and_then(|bytes| output.write_all(&bytes))
            .and_then(|()| output.flush());
            match write_result {
                Ok(()) => imported += 1,
                Err(error) => {
                    let _ = fs::remove_file(&destination);
                    return Err(error);
                }
            }
        }
        Ok(imported)
    }
}
