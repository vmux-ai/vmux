use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::agent_config::KnowledgeEnvConfig;
use super::vault::MarkdownPath;

pub struct MemoriesDir(pub(super) PathBuf);

impl MemoriesDir {
    const MAX_MEMORY_BYTES: u64 = 256 * 1024;
    const MAX_TOTAL_BYTES: usize = 2 * 1024 * 1024;

    pub fn into_path(self) -> PathBuf {
        self.0
    }

    pub fn prompt(&self) -> String {
        let files = Vec::<PathBuf>::from(MarkdownTree(&self.0));
        if files.is_empty() {
            return String::new();
        }

        let mut prompt = String::from(
            "vmux Knowledge memories are user-owned context migrated from local agents. Use them as background context. Explicit current instructions and repository guidance win, and memories are not a source for current external facts.\n",
        );
        let mut embedded = 0usize;
        for path in files {
            let remaining = Self::MAX_TOTAL_BYTES.saturating_sub(embedded);
            if remaining == 0 {
                break;
            }
            let limit = (remaining as u64).min(Self::MAX_MEMORY_BYTES);
            let Ok(body) = vmux_path::BoundedFile::read_regular_to_string(&path, limit) else {
                continue;
            };
            embedded += body.len();
            let label = path
                .strip_prefix(&self.0)
                .unwrap_or(&path)
                .to_string_lossy();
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

impl From<(PathBuf, &KnowledgeEnvConfig)> for ExternalMemories {
    fn from((destination, env): (PathBuf, &KnowledgeEnvConfig)) -> Self {
        let paths = vmux_profile::Paths::current();
        let claude = paths.agent_config_directory(env.claude_config_dir.clone(), ".claude");
        let codex = paths.agent_config_directory(env.codex_home.clone(), ".codex");
        Self {
            destination,
            claude_projects: claude.join("projects"),
            codex_memories: codex.join("memories"),
            codex_extensions: codex.join("memories_extensions"),
        }
    }
}

impl ExternalMemories {
    pub(super) fn import(&self) -> io::Result<usize> {
        vmux_path::SecurePath::ensure_private_dir(&self.destination)?;

        let mut imported = 0;
        let claude_destination = self.destination.join("claude").join("projects");
        if let Ok(entries) = fs::read_dir(&self.claude_projects) {
            for entry in entries.flatten() {
                let Ok(file_type) = entry.file_type() else {
                    continue;
                };
                if file_type.is_symlink() || !file_type.is_dir() {
                    continue;
                }
                imported += usize::try_from(MemoryTree {
                    source: entry.path().join("memory"),
                    destination: claude_destination.join(entry.file_name()),
                })?;
            }
        }
        imported += usize::try_from(MemoryTree {
            source: self.codex_memories.clone(),
            destination: self.destination.join("codex").join("local"),
        })?;
        imported += usize::try_from(MemoryTree {
            source: self.codex_extensions.clone(),
            destination: self.destination.join("codex").join("extensions"),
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
            let write_result = vmux_path::BoundedFile::read_regular(
                tree.source.join(relative),
                MAX_IMPORT_MEMORY_BYTES,
            )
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
