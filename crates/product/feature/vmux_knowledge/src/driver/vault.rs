use bevy_ecs::prelude::Component;
use std::ffi::{OsStr, OsString};
use std::fs::OpenOptions;
use std::io::{self, Read};
use std::path::{Component as PathComponent, Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

pub use super::memories::MemoriesDir;

#[derive(Clone, Component)]
pub struct KnowledgeVault {
    pub root: PathBuf,
}

pub struct VaultIo;

impl VaultIo {
    pub(super) fn read_regular_text(path: &Path, max_bytes: u64) -> io::Result<String> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
        let file = options.open(path)?;
        let opened = file.metadata()?;
        if !opened.file_type().is_file() || opened.len() > max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "knowledge file is not a regular file within size limit",
            ));
        }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        file.take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "knowledge file exceeds size limit",
            ));
        }
        String::from_utf8(bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    #[cfg(unix)]
    pub(super) fn apply_privacy(path: &Path, mode: u32) -> io::Result<()> {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    }

    #[cfg(not(unix))]
    pub(super) fn apply_privacy(_path: &Path, _mode: u32) -> io::Result<()> {
        Ok(())
    }

    #[cfg_attr(not(feature = "host"), allow(dead_code))]
    pub(crate) fn ensure(root: &Path) -> io::Result<()> {
        std::fs::create_dir_all(root)?;
        Self::apply_privacy(root, 0o700)?;
        for directory in KnowledgeVault::KNOWLEDGE_SECTIONS {
            let path = root.join(directory);
            std::fs::create_dir_all(&path)?;
            Self::apply_privacy(&path, 0o700)?;
        }
        for directory in KnowledgeVault::LEGACY_KNOWLEDGE_SECTIONS {
            let _ = std::fs::remove_dir(root.join(directory));
        }
        Ok(())
    }

    #[cfg(feature = "host")]
    pub(crate) fn ensure_repository(root: &Path) -> Result<(), String> {
        if std::fs::metadata(root.join(".git")).is_err() {
            vmux_git::worktree::CheckoutInfo::initialize(root).map_err(|error| error.0)?;
        }
        vmux_git::worktree::CheckoutInfo::try_from(root)
            .map_err(|error| error.0)?
            .ensure_initial_snapshot("Initialize Knowledge vault")
            .map_err(|error| error.0)
    }

    pub fn skills(root: &Path) -> SkillsDir {
        SkillsDir(root.join("skills"))
    }

    pub fn memories(root: &Path) -> MemoriesDir {
        MemoriesDir(root.join("memories"))
    }

    pub fn write_note(
        root: &Path,
        path: Option<&str>,
        title: &str,
        content: &str,
    ) -> Result<PathBuf, String> {
        let title = title.trim();
        if title.is_empty() || title.chars().count() > 200 {
            return Err("knowledge title must be 1 to 200 characters".to_string());
        }
        let content = content.trim();
        if content.is_empty() {
            return Err("knowledge content is empty".to_string());
        }
        if content.len() > KnowledgeVault::MAX_NOTE_BYTES {
            return Err("knowledge content exceeds 2 MiB".to_string());
        }
        let note = NotePath::parse(path, title)?;
        let destination = Self::create_parents(root, &note)?.join(note.file_name());
        match std::fs::symlink_metadata(&destination) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err("knowledge file cannot be a symlink".to_string());
            }
            Ok(metadata) if !metadata.is_file() => {
                return Err("knowledge destination is not a file".to_string());
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        let source = format!(
            "---\ntitle: {}\n---\n\n{}\n",
            serde_json::to_string(title).map_err(|error| error.to_string())?,
            content
        );
        vmux_path::AtomicFile::write_with_mode(&destination, source.as_bytes(), 0o600)
            .map_err(|error| error.to_string())?;
        Ok(destination)
    }

    pub fn patch_note(
        root: &Path,
        path: &str,
        section: Option<&str>,
        content: &str,
        replace_section: bool,
    ) -> Result<PathBuf, String> {
        let content = content.trim();
        if content.is_empty() {
            return Err("knowledge content is empty".to_string());
        }
        let note = NotePath::parse(Some(path), "note")?;
        let destination = Self::existing_parents(root, &note, path)?.join(note.file_name());
        match std::fs::symlink_metadata(&destination) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err("knowledge file cannot be a symlink".to_string());
            }
            Ok(metadata) if !metadata.is_file() => {
                return Err("knowledge destination is not a file".to_string());
            }
            Ok(metadata) if metadata.len() > KnowledgeVault::MAX_NOTE_BYTES as u64 => {
                return Err("knowledge content exceeds 2 MiB".to_string());
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(format!("knowledge note does not exist: {}", path.trim()));
            }
            Err(error) => return Err(error.to_string()),
        }
        let existing = Self::read_regular_text(&destination, KnowledgeVault::MAX_NOTE_BYTES as u64)
            .map_err(|error| {
                if error.kind() == io::ErrorKind::InvalidData {
                    "knowledge content exceeds 2 MiB".to_string()
                } else {
                    error.to_string()
                }
            })?;
        let updated =
            crate::outline::NotePatcher(&existing).apply(section, content, replace_section);
        if updated.len() > KnowledgeVault::MAX_NOTE_BYTES {
            return Err("knowledge content exceeds 2 MiB".to_string());
        }
        vmux_path::AtomicFile::write_with_mode(&destination, updated.as_bytes(), 0o600)
            .map_err(|error| error.to_string())?;
        Ok(destination)
    }

    fn existing_parents(root: &Path, note: &NotePath, raw_path: &str) -> Result<PathBuf, String> {
        match std::fs::symlink_metadata(root) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err("knowledge root cannot be a symlink".to_string());
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(format!(
                    "knowledge note does not exist: {}",
                    raw_path.trim()
                ));
            }
            Err(error) => return Err(error.to_string()),
        }
        let canonical_root = root.canonicalize().map_err(|error| error.to_string())?;
        let mut parent = canonical_root.clone();
        for component in note.parents() {
            parent.push(component);
            match std::fs::symlink_metadata(&parent) {
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    return Err("knowledge path cannot traverse a symlink".to_string());
                }
                Ok(metadata) if !metadata.is_dir() => {
                    return Err("knowledge parent path is not a directory".to_string());
                }
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return Err(format!(
                        "knowledge note does not exist: {}",
                        raw_path.trim()
                    ));
                }
                Err(error) => return Err(error.to_string()),
            }
            let canonical = parent.canonicalize().map_err(|error| error.to_string())?;
            if !canonical.starts_with(&canonical_root) {
                return Err("knowledge path escapes the knowledge root".to_string());
            }
        }
        Ok(parent)
    }

    fn create_parents(root: &Path, note: &NotePath) -> Result<PathBuf, String> {
        if std::fs::symlink_metadata(root).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
            return Err("knowledge root cannot be a symlink".to_string());
        }
        std::fs::create_dir_all(root).map_err(|error| error.to_string())?;
        Self::apply_privacy(root, 0o700).map_err(|error| error.to_string())?;
        let canonical_root = root.canonicalize().map_err(|error| error.to_string())?;
        let mut parent = canonical_root.clone();
        for component in note.parents() {
            parent.push(component);
            match std::fs::symlink_metadata(&parent) {
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    return Err("knowledge path cannot traverse a symlink".to_string());
                }
                Ok(metadata) if !metadata.is_dir() => {
                    return Err("knowledge parent path is not a directory".to_string());
                }
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    std::fs::create_dir(&parent).map_err(|error| error.to_string())?;
                    Self::apply_privacy(&parent, 0o700).map_err(|error| error.to_string())?;
                }
                Err(error) => return Err(error.to_string()),
            }
            let canonical = parent.canonicalize().map_err(|error| error.to_string())?;
            if !canonical.starts_with(&canonical_root) {
                return Err("knowledge path escapes the knowledge root".to_string());
            }
        }
        Ok(parent)
    }
}

impl KnowledgeVault {
    const KNOWLEDGE_SECTIONS: [&'static str; 5] =
        ["skills", "memories", "projects", "meetings", "handbook"];
    const LEGACY_KNOWLEDGE_SECTIONS: [&'static str; 4] =
        ["decisions", "runbooks", "research", "templates"];
    const MAX_NOTE_BYTES: usize = 2 * 1024 * 1024;

    #[cfg(feature = "host")]
    pub fn user() -> Self {
        Self::at(
            vmux_ecs::profile::ProfilePaths::current()
                .config()
                .join("knowledge"),
        )
    }

    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }
}

struct NotePath {
    parents: Vec<OsString>,
    file_name: OsString,
}

impl NotePath {
    fn parse(requested: Option<&str>, title: &str) -> Result<Self, String> {
        let relative = match requested.map(str::trim).filter(|path| !path.is_empty()) {
            Some(path) => PathBuf::from(path),
            None => PathBuf::from("projects").join(format!("{}.md", Self::slug(title))),
        };
        if relative.is_absolute() {
            return Err("knowledge path must be relative".to_string());
        }
        let mut components = Vec::new();
        for component in relative.components() {
            let PathComponent::Normal(value) = component else {
                return Err("knowledge path contains an invalid component".to_string());
            };
            components.push(value.to_os_string());
        }
        if components.len() < 2 {
            return Err("knowledge path must include a section and file name".to_string());
        }
        let section = components[0].to_string_lossy();
        if !KnowledgeVault::KNOWLEDGE_SECTIONS.contains(&section.as_ref()) {
            return Err(
                "knowledge path must start with skills, memories, projects, meetings, or handbook"
                    .to_string(),
            );
        }
        if !MarkdownPath(&relative).is_note() {
            return Err("knowledge file must use .md, .markdown, or .mdx".to_string());
        }
        let Some(file_name) = components.pop() else {
            return Err("knowledge path must include a section and file name".to_string());
        };
        Ok(Self {
            parents: components,
            file_name,
        })
    }

    fn parents(&self) -> &[OsString] {
        &self.parents
    }

    fn file_name(&self) -> &OsStr {
        &self.file_name
    }

    fn slug(title: &str) -> String {
        let mut slug = String::new();
        let mut separator = false;
        for character in title.chars().flat_map(char::to_lowercase) {
            if character.is_alphanumeric() {
                if separator && !slug.is_empty() {
                    slug.push('-');
                }
                slug.push(character);
                separator = false;
            } else {
                separator = true;
            }
            if slug.chars().count() >= 80 {
                break;
            }
        }
        let slug = slug.trim_matches('-');
        if slug.is_empty() {
            return "note".to_string();
        }
        slug.to_string()
    }
}

#[derive(Clone, Copy)]
pub(super) struct MarkdownPath<'a>(pub(super) &'a Path);

impl MarkdownPath<'_> {
    const EXTENSIONS: [&'static str; 3] = ["md", "markdown", "mdx"];

    pub(super) fn is_note(self) -> bool {
        let Some(extension) = self.0.extension().and_then(|value| value.to_str()) else {
            return false;
        };
        for candidate in Self::EXTENSIONS {
            if extension.eq_ignore_ascii_case(candidate) {
                return true;
            }
        }
        false
    }
}

pub struct SkillsDir(PathBuf);

impl SkillsDir {
    const MAX_SKILLS: usize = 64;
    const MAX_EMBEDDED_BYTES: usize = 24 * 1024;

    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    pub fn into_path(self) -> PathBuf {
        self.0
    }

    pub fn skills(&self) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(&self.0) else {
            return Vec::new();
        };
        let mut skills = Vec::new();
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() || !file_type.is_dir() {
                continue;
            }
            let path = entry.path();
            if path.join("SKILL.md").is_file() {
                skills.push(path);
            }
        }
        skills.sort();
        skills
    }

    pub fn skill_files(&self) -> Vec<PathBuf> {
        let mut files = Vec::new();
        for skill in self.skills() {
            files.push(skill.join("SKILL.md"));
        }
        files
    }

    pub fn prompt(&self) -> String {
        let mut files = SkillTree(&self.0).files();
        files.truncate(Self::MAX_SKILLS);
        if files.is_empty() {
            return String::new();
        }

        let mut prompt = String::from(
            "vmux Knowledge skill instructions are already loaded below for this conversation. Apply them directly. Do not read their SKILL.md files again unless explicitly asked to refresh.\n",
        );

        let mut embedded = 0usize;
        for path in files {
            let remaining = Self::MAX_EMBEDDED_BYTES.saturating_sub(embedded);
            if remaining == 0 {
                break;
            }
            let Ok(body) = VaultIo::read_regular_text(&path, remaining as u64) else {
                continue;
            };
            embedded += body.len();
            let label = path
                .parent()
                .and_then(Path::file_name)
                .map(|name| name.to_string_lossy())
                .unwrap_or_default();
            prompt.push_str("\n<vmux-knowledge-instructions name=\"");
            prompt.push_str(&label);
            prompt.push_str("\">\n");
            prompt.push_str(&body);
            if !body.ends_with('\n') {
                prompt.push('\n');
            }
            prompt.push_str("</vmux-knowledge-instructions>\n");
        }
        prompt
    }
}

#[derive(Clone, Copy)]
struct SkillTree<'a>(&'a Path);

impl SkillTree<'_> {
    fn files(self) -> Vec<PathBuf> {
        let mut files = Vec::new();
        self.walk(&mut files);
        files.sort();
        files
    }

    fn walk(self, files: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(self.0) else {
            return;
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            let path = entry.path();
            if file_type.is_dir() {
                SkillTree(&path).walk(files);
                continue;
            }
            if file_type.is_file()
                && path
                    .file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case("SKILL.md"))
            {
                files.push(path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::memories::ExternalMemories;
    use super::*;
    use crate::MarkdownMetadata;

    #[test]
    fn writes_private_markdown_note_under_projects_by_default() {
        let temp = tempfile::tempdir().unwrap();
        let path =
            VaultIo::write_note(temp.path(), None, "YC Startup School", "Useful content").unwrap();
        let source = std::fs::read_to_string(&path).unwrap();

        assert_eq!(
            path,
            temp.path()
                .canonicalize()
                .unwrap()
                .join("projects/yc-startup-school.md")
        );
        assert_eq!(MarkdownMetadata::parse(&source).title, "YC Startup School");
        assert!(source.ends_with("Useful content\n"));
    }

    #[test]
    fn rejects_knowledge_path_escape_and_non_markdown_files() {
        let temp = tempfile::tempdir().unwrap();
        let vault = KnowledgeVault::at(temp.path());

        assert!(VaultIo::write_note(&vault.root, Some("../outside.md"), "Title", "Body").is_err());
        assert!(
            VaultIo::write_note(&vault.root, Some("projects/note.txt"), "Title", "Body").is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinks_inside_knowledge_root() {
        let temp = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(temp.path().join("projects")).unwrap();
        std::os::unix::fs::symlink(outside.path(), temp.path().join("projects/linked")).unwrap();

        assert!(
            VaultIo::write_note(
                temp.path(),
                Some("projects/linked/note.md"),
                "Title",
                "Body"
            )
            .is_err()
        );
    }

    #[test]
    fn loads_sorted_skill_bodies_without_file_catalog() {
        let temp = tempfile::tempdir().unwrap();
        let vault = KnowledgeVault::at(temp.path());
        let skills = VaultIo::skills(&vault.root).into_path();
        let beta = skills.join("beta");
        let alpha = skills.join("alpha");
        std::fs::create_dir_all(&beta).unwrap();
        std::fs::create_dir_all(&alpha).unwrap();
        std::fs::write(beta.join("SKILL.md"), "# Beta").unwrap();
        std::fs::write(alpha.join("SKILL.md"), "# Alpha").unwrap();
        let prompt = VaultIo::skills(&vault.root).prompt();
        assert!(prompt.find("alpha").unwrap() < prompt.find("beta").unwrap());
        assert!(prompt.contains("# Alpha"));
        assert!(prompt.contains("# Beta"));
        assert!(prompt.contains("already loaded below for this conversation"));
        assert!(prompt.contains("Do not read their SKILL.md files again"));
        assert!(!prompt.contains(&temp.path().to_string_lossy().to_string()));
        assert!(!prompt.contains("Skill catalog"));
    }

    #[test]
    fn migrates_all_external_markdown_memories_without_overwriting_edits() {
        let temp = tempfile::tempdir().unwrap();
        let claude = temp.path().join("claude-projects");
        let codex = temp.path().join("codex-memories");
        let extensions = temp.path().join("codex-extensions");
        let destination = temp.path().join("knowledge-memories");
        std::fs::create_dir_all(claude.join("project-a/memory/nested")).unwrap();
        std::fs::create_dir_all(&codex).unwrap();
        std::fs::create_dir_all(extensions.join("chronicle")).unwrap();
        std::fs::write(claude.join("project-a/memory/MEMORY.md"), "claude index").unwrap();
        std::fs::write(
            claude.join("project-a/memory/nested/topic.md"),
            "claude topic",
        )
        .unwrap();
        std::fs::write(claude.join("project-a/memory/ignored.json"), "ignored").unwrap();
        std::fs::write(codex.join("durable.md"), "codex durable").unwrap();
        std::fs::write(extensions.join("chronicle/recent.mdx"), "chronicle").unwrap();
        let external = ExternalMemories {
            destination: destination.clone(),
            claude_projects: claude.clone(),
            codex_memories: codex,
            codex_extensions: extensions,
        };

        assert_eq!(external.import().unwrap(), 4);
        assert_eq!(
            std::fs::read_to_string(destination.join("claude/projects/project-a/MEMORY.md"))
                .unwrap(),
            "claude index"
        );
        assert_eq!(
            std::fs::read_to_string(destination.join("codex/local/durable.md")).unwrap(),
            "codex durable"
        );
        let migrated = destination.join("claude/projects/project-a/MEMORY.md");
        std::fs::write(&migrated, "vmux edit").unwrap();
        std::fs::write(claude.join("project-a/memory/MEMORY.md"), "source edit").unwrap();
        assert_eq!(external.import().unwrap(), 0);
        assert_eq!(std::fs::read_to_string(migrated).unwrap(), "vmux edit");
    }

    #[test]
    fn embeds_every_migrated_memory_in_sorted_order() {
        let temp = tempfile::tempdir().unwrap();
        let vault = KnowledgeVault::at(temp.path());
        let memories = VaultIo::memories(&vault.root).into_path();
        std::fs::create_dir_all(memories.join("nested")).unwrap();
        std::fs::write(memories.join("z.md"), "Zulu").unwrap();
        std::fs::write(memories.join("nested/a.markdown"), "Alpha").unwrap();
        let prompt = VaultIo::memories(&vault.root).prompt();
        assert!(prompt.find("nested/a.markdown").unwrap() < prompt.find("z.md").unwrap());
        assert!(prompt.contains("Alpha"));
        assert!(prompt.contains("Zulu"));
    }

    #[test]
    fn patch_note_rejects_oversized_existing_file() {
        let temp = tempfile::tempdir().unwrap();
        let vault = KnowledgeVault::at(temp.path());
        VaultIo::ensure(&vault.root).unwrap();
        let path = vault.root.join("projects/big.md");
        let oversized = vec![b'a'; KnowledgeVault::MAX_NOTE_BYTES + 16];
        std::fs::write(&path, oversized).unwrap();

        let err =
            VaultIo::patch_note(&vault.root, "projects/big.md", None, "append", false).unwrap_err();
        assert!(err.contains("2 MiB"));
    }

    #[cfg(unix)]
    #[test]
    fn skips_oversized_and_fifo_skills_memories_and_snapshots() {
        let temp = tempfile::tempdir().unwrap();
        let vault = KnowledgeVault::at(temp.path());
        let skills = VaultIo::skills(&vault.root).into_path();
        std::fs::create_dir_all(skills.join("huge")).unwrap();
        std::fs::create_dir_all(skills.join("ok")).unwrap();
        std::fs::write(skills.join("huge/SKILL.md"), "x".repeat(30_000)).unwrap();
        std::fs::write(skills.join("ok/SKILL.md"), "# Ok").unwrap();
        let prompt = VaultIo::skills(&vault.root).prompt();
        assert!(prompt.contains("# Ok"));
        assert!(!prompt.contains("huge"));

        let fifo = temp.path().join("fifo.md");
        let c_fifo = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(VaultIo::read_regular_text(&fifo, 1024).is_err());
        let snapshot = super::super::snapshot::RawSnapshot::capture(temp.path()).unwrap();
        assert!(snapshot.files.iter().all(|file| file.path != fifo));
    }
}
