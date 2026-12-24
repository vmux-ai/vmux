use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::agent_config::{KnowledgeEnvConfig, ProcessKnowledgeEnv};
use super::vault::MarkdownPath;

pub struct MemoriesDir(pub(super) PathBuf);

impl MemoriesDir {
    const MAX_MEMORY_BYTES: u64 = 256 * 1024;
    const MAX_TOTAL_BYTES: usize = 2 * 1024 * 1024;

    pub fn into_path(self) -> PathBuf {
        self.0
    }

    pub fn import_external(&self) -> io::Result<usize> {
        self.import_external_with(&KnowledgeEnvConfig::from(ProcessKnowledgeEnv))
    }

    pub(super) fn import_external_with(&self, env: &KnowledgeEnvConfig) -> io::Result<usize> {
        ExternalMemories::from_env(self.0.clone(), env).import()
    }

    pub fn prompt(&self) -> String {
        let files = MarkdownTree(&self.0).files();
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

impl MarkdownTree<'_> {
    fn files(self) -> Vec<PathBuf> {
        let mut files = Vec::new();
        self.walk(&mut files);
        files.sort();
        files
    }

    fn walk(self, files: &mut Vec<PathBuf>) {
        let Ok(metadata) = std::fs::symlink_metadata(self.0) else {
            return;
        };
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return;
        }
        let Ok(entries) = std::fs::read_dir(self.0) else {
            return;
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
                MarkdownTree(&path).walk(files);
                continue;
            }
            if file_type.is_file() && MarkdownPath(&path).is_note() {
                files.push(path);
            }
        }
    }
}

pub(super) struct ExternalMemories {
    pub(super) destination: PathBuf,
    pub(super) claude_projects: PathBuf,
    pub(super) codex_memories: PathBuf,
    pub(super) codex_extensions: PathBuf,
}

impl ExternalMemories {
    fn from_env(destination: PathBuf, env: &KnowledgeEnvConfig) -> Self {
        let paths = vmux_ecs::profile::ProfilePaths::current();
        let claude = paths.agent_config_directory(env.claude_config_dir.clone(), ".claude");
        let codex = paths.agent_config_directory(env.codex_home.clone(), ".codex");
        Self {
            destination,
            claude_projects: claude.join("projects"),
            codex_memories: codex.join("memories"),
            codex_extensions: codex.join("memories_extensions"),
        }
    }

    pub(super) fn import(&self) -> io::Result<usize> {
        vmux_path::SecurePath::ensure_private_dir(&self.destination)?;

        let mut imported = self.import_claude()?;
        imported += MemoryTree {
            source: self.codex_memories.clone(),
            destination: self.destination.join("codex").join("local"),
        }
        .import()?;
        imported += MemoryTree {
            source: self.codex_extensions.clone(),
            destination: self.destination.join("codex").join("extensions"),
        }
        .import()?;
        Ok(imported)
    }

    fn import_claude(&self) -> io::Result<usize> {
        let destination = self.destination.join("claude").join("projects");
        let Ok(entries) = std::fs::read_dir(&self.claude_projects) else {
            return Ok(0);
        };
        let mut imported = 0;
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() || !file_type.is_dir() {
                continue;
            }
            imported += MemoryTree {
                source: entry.path().join("memory"),
                destination: destination.join(entry.file_name()),
            }
            .import()?;
        }
        Ok(imported)
    }
}

struct MemoryTree {
    source: PathBuf,
    destination: PathBuf,
}

impl MemoryTree {
    fn import(&self) -> io::Result<usize> {
        let mut imported = 0;
        for file in MarkdownTree(&self.source).files() {
            let Ok(relative) = file.strip_prefix(&self.source) else {
                continue;
            };
            imported += usize::from(self.copy_new(relative)?);
        }
        Ok(imported)
    }

    fn copy_new(&self, relative: &Path) -> io::Result<bool> {
        let destination = self.destination.join(relative);
        let Some(parent) = destination.parent() else {
            return Ok(false);
        };
        std::fs::create_dir_all(parent)?;
        let mut output = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&destination)
        {
            Ok(output) => output,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(false),
            Err(error) => return Err(error),
        };
        match self.fill(relative, &mut output) {
            Ok(()) => Ok(true),
            Err(error) => {
                let _ = std::fs::remove_file(&destination);
                Err(error)
            }
        }
    }

    fn fill(&self, relative: &Path, output: &mut std::fs::File) -> io::Result<()> {
        const MAX_IMPORT_MEMORY_BYTES: u64 = 16 * 1024 * 1024;
        let path = self.source.join(relative);
        let bytes = vmux_path::BoundedFile::read_regular(&path, MAX_IMPORT_MEMORY_BYTES)?;
        output.write_all(&bytes)?;
        output.flush()
    }
}
