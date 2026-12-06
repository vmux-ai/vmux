use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

use super::vault::{KnowledgeVault, SkillsDir};

mod links;
#[cfg(test)]
mod tests;
mod toml;

struct AgentConfigPaths {
    claude_instructions: PathBuf,
    claude_settings: PathBuf,
    claude_skills: PathBuf,
    codex_instructions: PathBuf,
    codex_config: PathBuf,
    codex_memories: PathBuf,
    codex_extension_memories: PathBuf,
    vibe_instructions: PathBuf,
    vibe_config: PathBuf,
}

impl KnowledgeVault {
    pub(crate) fn sync_agent_configs(&self) -> io::Result<()> {
        AgentConfigPaths::sync_vault(self)
    }
}

impl AgentConfigPaths {
    const KNOWLEDGE_START: &'static str = "<!-- vmux-knowledge:start -->";
    const KNOWLEDGE_END: &'static str = "<!-- vmux-knowledge:end -->";
    const CODEX_SKILLS_START: &'static str = "# vmux-knowledge-skills:start";
    const CODEX_SKILLS_END: &'static str = "# vmux-knowledge-skills:end";
    const MIN_CODEX_PROJECT_DOC_BYTES: usize = 1024 * 1024;
    const CODEX_PROJECT_DOC_HEADROOM: usize = 256 * 1024;

    fn sync_vault(vault: &KnowledgeVault) -> io::Result<()> {
        let _access = Self::lock()?;
        vault.memories().import_external()?;
        let skills = vault.skills().into_path();
        let memories = vault.memories().into_path();
        std::fs::create_dir_all(&skills)?;
        std::fs::create_dir_all(&memories)?;
        let canonical = vault.root().join("AGENTS.md");
        Self::from_env().sync(&skills, &memories, &canonical)
    }

    fn lock() -> io::Result<MutexGuard<'static, ()>> {
        static ACCESS: OnceLock<Mutex<()>> = OnceLock::new();
        ACCESS
            .get_or_init(Default::default)
            .lock()
            .map_err(|error| io::Error::other(error.to_string()))
    }

    fn from_env() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        let claude = std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".claude"));
        let codex = std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".codex"));
        let vibe = std::env::var_os("VIBE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".vibe"));
        Self {
            claude_instructions: claude.join("CLAUDE.md"),
            claude_settings: claude.join("settings.json"),
            claude_skills: claude.join("skills"),
            codex_instructions: codex.join("AGENTS.md"),
            codex_config: codex.join("config.toml"),
            codex_memories: codex.join("memories"),
            codex_extension_memories: codex.join("memories_extensions"),
            vibe_instructions: vibe.join("AGENTS.md"),
            vibe_config: vibe.join("config.toml"),
        }
    }

    fn sync(&self, skills_root: &Path, memories_root: &Path, canonical: &Path) -> io::Result<()> {
        let skills = SkillsDir::at(skills_root).skills();
        let mut error = None;
        Self::keep_first_error(
            &mut error,
            Self::link_instructions(&self.claude_instructions, canonical),
        );
        let claude_memories = memories_root.join("claude").join("auto");
        Self::keep_first_error(
            &mut error,
            std::fs::create_dir_all(&claude_memories)
                .and_then(|_| Self::sync_claude_settings(&self.claude_settings, &claude_memories)),
        );
        Self::keep_first_error(
            &mut error,
            Self::sync_claude_skills(&self.claude_skills, skills_root, &skills),
        );
        Self::keep_first_error(
            &mut error,
            Self::link_instructions(&self.codex_instructions, canonical),
        );
        Self::keep_first_error(
            &mut error,
            Self::sync_codex_config(&self.codex_config, &skills, 0),
        );
        Self::keep_first_error(
            &mut error,
            Self::redirect_empty_directory(
                &self.codex_memories,
                &memories_root.join("codex").join("local"),
            ),
        );
        Self::keep_first_error(
            &mut error,
            Self::redirect_empty_directory(
                &self.codex_extension_memories,
                &memories_root.join("codex").join("extensions"),
            ),
        );
        Self::keep_first_error(
            &mut error,
            Self::link_instructions(&self.vibe_instructions, canonical),
        );
        Self::keep_first_error(
            &mut error,
            Self::sync_vibe_config(&self.vibe_config, skills_root),
        );
        error.map_or(Ok(()), Err)
    }

    fn keep_first_error(first: &mut Option<io::Error>, result: io::Result<()>) {
        if first.is_none()
            && let Err(error) = result
        {
            *first = Some(error);
        }
    }

    fn sync_claude_settings(path: &Path, memories: &Path) -> io::Result<()> {
        let existing = Self::read_optional(path)?;
        let mut settings = if existing.is_empty() {
            serde_json::json!({})
        } else {
            serde_json::from_str::<serde_json::Value>(&existing)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
        };
        let object = settings.as_object_mut().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Claude settings root must be an object",
            )
        })?;
        object.insert(
            "autoMemoryDirectory".to_string(),
            serde_json::Value::String(memories.to_string_lossy().into_owned()),
        );
        let mut updated = serde_json::to_string_pretty(&settings)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        updated.push('\n');
        Self::write_changed(path, &existing, &updated)
    }

    fn read_optional(path: &Path) -> io::Result<String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            Err(error) => Err(error),
        }
    }

    fn write_changed(path: &Path, existing: &str, updated: &str) -> io::Result<()> {
        if existing == updated {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, updated)
    }
}
