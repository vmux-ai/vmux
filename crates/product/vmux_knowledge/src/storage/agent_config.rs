use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::Resource;

use super::memories::ExternalMemories;
use super::vault::{KnowledgeVault, SkillsDir};
use links::{LinkInstructionsFn, RedirectDirFn, SyncClaudeSkills};
use toml::{SyncCodexConfigFn, SyncVibeConfigFn};

mod links;
#[cfg(test)]
mod tests;
mod toml;

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct KnowledgeEnvConfig {
    pub claude_config_dir: Option<PathBuf>,
    pub codex_home: Option<PathBuf>,
    pub vibe_home: Option<PathBuf>,
}

pub(crate) struct ProcessKnowledgeEnv;

impl From<ProcessKnowledgeEnv> for KnowledgeEnvConfig {
    fn from(_: ProcessKnowledgeEnv) -> Self {
        let mut config = Self::default();
        for (key, value) in env::vars_os() {
            if key == "CLAUDE_CONFIG_DIR" {
                config.claude_config_dir = Some(PathBuf::from(value));
            } else if key == "CODEX_HOME" {
                config.codex_home = Some(PathBuf::from(value));
            } else if key == "VIBE_HOME" {
                config.vibe_home = Some(PathBuf::from(value));
            }
        }
        config
    }
}

#[derive(Default)]
pub(crate) struct AgentConfigPaths {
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

impl From<&KnowledgeEnvConfig> for AgentConfigPaths {
    fn from(env: &KnowledgeEnvConfig) -> Self {
        let paths = vmux_profile::Paths::current();
        let claude = vmux_profile::AgentConfigDirectory::from((
            &paths,
            env.claude_config_dir.clone(),
            ".claude",
        ))
        .0;
        let codex =
            vmux_profile::AgentConfigDirectory::from((&paths, env.codex_home.clone(), ".codex")).0;
        let vibe =
            vmux_profile::AgentConfigDirectory::from((&paths, env.vibe_home.clone(), ".vibe")).0;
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
}

impl AgentConfigPaths {
    const KNOWLEDGE_START: &'static str = "<!-- vmux-knowledge:start -->";
    const KNOWLEDGE_END: &'static str = "<!-- vmux-knowledge:end -->";
    const CODEX_SKILLS_START: &'static str = "# vmux-knowledge-skills:start";
    const CODEX_SKILLS_END: &'static str = "# vmux-knowledge-skills:end";
    const MIN_CODEX_PROJECT_DOC_BYTES: usize = 1024 * 1024;
    const CODEX_PROJECT_DOC_HEADROOM: usize = 256 * 1024;
}

impl TryFrom<(&KnowledgeVault, &KnowledgeEnvConfig)> for AgentConfigPaths {
    type Error = io::Error;

    fn try_from((vault, env): (&KnowledgeVault, &KnowledgeEnvConfig)) -> io::Result<Self> {
        let (skills, memories) = (vault.root.join("skills"), vault.root.join("memories"));
        let _ = usize::try_from(&ExternalMemories::from((memories.clone(), env)))?;
        fs::create_dir_all(&skills)?;
        fs::create_dir_all(&memories)?;
        let paths = Self::from(env);
        let canonical = vault.root.join("AGENTS.md");
        SyncAgentConfigFn::from(&paths)(&skills, &memories, &canonical)?;
        Ok(paths)
    }
}

pub(super) type SyncAgentConfigFn<'a> = Box<dyn FnOnce(&Path, &Path, &Path) -> io::Result<()> + 'a>;

impl<'a> From<&'a AgentConfigPaths> for SyncAgentConfigFn<'a> {
    fn from(paths: &'a AgentConfigPaths) -> Self {
        Box::new(move |skills_root, memories_root, canonical| {
            let skills = Vec::<PathBuf>::from(&SkillsDir::from(skills_root));
            let claude_memories = memories_root.join("claude").join("auto");
            let sync_claude_settings = || -> io::Result<()> {
                fs::create_dir_all(&claude_memories)?;
                let existing = ReadConfigFn::from(paths)(&paths.claude_settings)?;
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
                    serde_json::Value::String(claude_memories.to_string_lossy().into_owned()),
                );
                let mut updated = serde_json::to_string_pretty(&settings)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                updated.push('\n');
                WriteConfigFn::from(paths)(&paths.claude_settings, &existing, &updated)
            };
            let mut error = None;
            for result in [
                LinkInstructionsFn::from(paths)(&paths.claude_instructions, canonical),
                sync_claude_settings(),
                SyncClaudeSkills::from(paths)(skills_root, &skills),
                LinkInstructionsFn::from(paths)(&paths.codex_instructions, canonical),
                SyncCodexConfigFn::from(paths)(&paths.codex_config, &skills, 0),
                RedirectDirFn::from(paths)(
                    &paths.codex_memories,
                    &memories_root.join("codex").join("local"),
                )
                .map(|_| ()),
                RedirectDirFn::from(paths)(
                    &paths.codex_extension_memories,
                    &memories_root.join("codex").join("extensions"),
                )
                .map(|_| ()),
                LinkInstructionsFn::from(paths)(&paths.vibe_instructions, canonical),
                SyncVibeConfigFn::from(paths)(&paths.vibe_config, skills_root).map(|_| ()),
            ] {
                if error.is_none()
                    && let Err(next) = result
                {
                    error = Some(next);
                }
            }
            error.map_or(Ok(()), Err)
        })
    }
}

pub(super) type ReadConfigFn = Box<dyn FnOnce(&Path) -> io::Result<String>>;

impl From<&AgentConfigPaths> for ReadConfigFn {
    fn from(_: &AgentConfigPaths) -> Self {
        Box::new(|path| {
            const MAX_CONFIG_BYTES: u64 = 4 * 1024 * 1024;
            vmux_path::BoundedFile::read_optional_following_symlinks_to_string(
                path,
                MAX_CONFIG_BYTES,
            )
            .map(Option::unwrap_or_default)
        })
    }
}

pub(super) type WriteConfigFn = Box<dyn FnOnce(&Path, &str, &str) -> io::Result<()>>;

impl From<&AgentConfigPaths> for WriteConfigFn {
    fn from(_: &AgentConfigPaths) -> Self {
        Box::new(|path, existing, updated| {
            if existing == updated {
                return Ok(());
            }
            let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            vmux_path::AtomicFile::write(&target, updated.as_bytes())
        })
    }
}
