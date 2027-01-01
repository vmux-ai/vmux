use bevy_ecs::prelude::Component;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Component as PathComponent, Path, PathBuf};
use vmux_git::worktree::{CheckoutInfo, InitCheckout, InitialSnapshot};

pub use super::memories::MemoriesDir;
use crate::outline::{NotePatcher, PatchApplyFn};

const KNOWLEDGE_SECTIONS: [&str; 5] = ["skills", "memories", "projects", "meetings", "handbook"];
const LEGACY_KNOWLEDGE_SECTIONS: [&str; 4] = ["decisions", "runbooks", "research", "templates"];
const MAX_NOTE_BYTES: usize = 2 * 1024 * 1024;
const MARKDOWN_EXTENSIONS: [&str; 3] = ["md", "markdown", "mdx"];
const MAX_SKILLS: usize = 64;
const MAX_EMBEDDED_BYTES: usize = 24 * 1024;

#[derive(Clone, Component)]
pub struct Vault {
    pub root: PathBuf,
}

pub struct UserVault;

impl From<UserVault> for Vault {
    fn from(_: UserVault) -> Self {
        Self::from(vmux_profile::Paths::from(()).config.join("knowledge"))
    }
}

impl From<PathBuf> for Vault {
    fn from(root: PathBuf) -> Self {
        Self { root }
    }
}

impl From<&Path> for Vault {
    fn from(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }
}

#[derive(Clone, Copy)]
pub struct VaultIo<'a>(pub &'a Path);

pub(crate) struct EnsuredVault;

impl TryFrom<VaultIo<'_>> for EnsuredVault {
    type Error = io::Error;

    fn try_from(io: VaultIo<'_>) -> io::Result<Self> {
        vmux_path::PrivateDirEnsured::try_from(io.0).map(|_| ())?;
        for directory in KNOWLEDGE_SECTIONS {
            let path = io.0.join(directory);
            vmux_path::PrivateDirEnsured::try_from(path.as_ref()).map(|_| ())?;
        }
        for directory in LEGACY_KNOWLEDGE_SECTIONS {
            let _ = fs::remove_dir(io.0.join(directory));
        }
        Ok(Self)
    }
}

pub(crate) struct EnsuredVaultRepository;

impl TryFrom<VaultIo<'_>> for EnsuredVaultRepository {
    type Error = String;

    fn try_from(io: VaultIo<'_>) -> Result<Self, Self::Error> {
        if fs::metadata(io.0.join(".git")).is_err() {
            CheckoutInfo::try_from(InitCheckout(io.0)).map_err(|error| error.0)?;
        }
        let checkout = CheckoutInfo::try_from(io.0).map_err(|error| error.0)?;
        <()>::try_from(InitialSnapshot(&checkout, "Initialize Knowledge vault"))
            .map_err(|error| error.0)?;
        Ok(Self)
    }
}

impl From<VaultIo<'_>> for SkillsDir {
    fn from(io: VaultIo<'_>) -> Self {
        Self(io.0.join("skills"))
    }
}

impl From<VaultIo<'_>> for MemoriesDir {
    fn from(io: VaultIo<'_>) -> Self {
        Self(io.0.join("memories"))
    }
}

pub struct WrittenVaultNote(pub PathBuf);

impl TryFrom<(&Path, Option<&str>, &str, &str)> for WrittenVaultNote {
    type Error = String;

    fn try_from(
        (root, path, title, content): (&Path, Option<&str>, &str, &str),
    ) -> Result<Self, Self::Error> {
        let title = title.trim();
        if title.is_empty() || title.chars().count() > 200 {
            return Err("knowledge title must be 1 to 200 characters".to_string());
        }
        let content = content.trim();
        if content.is_empty() {
            return Err("knowledge content is empty".to_string());
        }
        if content.len() > MAX_NOTE_BYTES {
            return Err("knowledge content exceeds 2 MiB".to_string());
        }
        let note = NotePath::try_from((path, title))?;
        let destination = CreatableNoteFile::try_from(NoteDestination { root, note: &note })?.0;
        let source = format!(
            "---\ntitle: {}\n---\n\n{}\n",
            serde_json::to_string(title).map_err(|error| error.to_string())?,
            content
        );
        vmux_path::AtomicPublication::from((
            destination.as_ref(),
            source.as_bytes(),
            vmux_path::SecurePath::PRIVATE_FILE_MODE,
        ))
        .result
        .map_err(|error| error.to_string())?;
        Ok(Self(destination))
    }
}

pub struct PatchedVaultNote(pub PathBuf);

impl TryFrom<(&Path, &str, Option<&str>, &str, bool)> for PatchedVaultNote {
    type Error = String;

    fn try_from(
        (root, path, section, content, replace_section): (&Path, &str, Option<&str>, &str, bool),
    ) -> Result<Self, Self::Error> {
        let content = content.trim();
        if content.is_empty() {
            return Err("knowledge content is empty".to_string());
        }
        let note = NotePath::try_from((Some(path), "note"))?;
        let destination =
            ExistingNoteFile::try_from((NoteDestination { root, note: &note }, path))?.0;
        let existing = String::try_from(vmux_path::BoundedRegular(
            destination.as_ref(),
            MAX_NOTE_BYTES as u64,
        ))
        .map_err(|error| {
            if error.kind() == io::ErrorKind::InvalidData {
                "knowledge content exceeds 2 MiB".to_string()
            } else {
                error.to_string()
            }
        })?;
        let updated = PatchApplyFn::from(NotePatcher(&existing))(section, content, replace_section);
        if updated.len() > MAX_NOTE_BYTES {
            return Err("knowledge content exceeds 2 MiB".to_string());
        }
        vmux_path::AtomicPublication::from((
            destination.as_ref(),
            updated.as_bytes(),
            vmux_path::SecurePath::PRIVATE_FILE_MODE,
        ))
        .result
        .map_err(|error| error.to_string())?;
        Ok(Self(destination))
    }
}

pub struct OpenedVaultNote(pub Option<PathBuf>);

impl TryFrom<(&Path, &Path, &str)> for OpenedVaultNote {
    type Error = String;

    fn try_from((root, requested, title): (&Path, &Path, &str)) -> Result<Self, Self::Error> {
        let Ok(relative) = requested.strip_prefix(root) else {
            return Ok(Self(None));
        };
        if requested.exists() {
            let Ok(canonical_root) = root.canonicalize() else {
                return Ok(Self(None));
            };
            let Ok(metadata) = fs::symlink_metadata(requested) else {
                return Ok(Self(None));
            };
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return Ok(Self(None));
            }
            let Ok(path) = requested.canonicalize() else {
                return Ok(Self(None));
            };
            if !path.starts_with(canonical_root) {
                return Ok(Self(None));
            }
            return Ok(Self(Some(path)));
        }
        let relative = relative.to_string_lossy();
        let body = format!("# {title}");
        WrittenVaultNote::try_from((root, Some(relative.as_ref()), title, body.as_str()))
            .map(|written| Self(Some(written.0)))
    }
}

struct NoteDestination<'a> {
    root: &'a Path,
    note: &'a NotePath,
}

struct CreatableNoteFile(PathBuf);

impl TryFrom<NoteDestination<'_>> for CreatableNoteFile {
    type Error = String;

    fn try_from(target: NoteDestination<'_>) -> Result<Self, Self::Error> {
        let destination = NoteParentDir::try_from((&target, true, ""))?
            .0
            .join(&target.note.file_name);
        match fs::symlink_metadata(&destination) {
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
        Ok(Self(destination))
    }
}

struct ExistingNoteFile(PathBuf);

impl TryFrom<(NoteDestination<'_>, &str)> for ExistingNoteFile {
    type Error = String;

    fn try_from((target, raw_path): (NoteDestination<'_>, &str)) -> Result<Self, Self::Error> {
        let destination = NoteParentDir::try_from((&target, false, raw_path))?
            .0
            .join(&target.note.file_name);
        match fs::symlink_metadata(&destination) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err("knowledge file cannot be a symlink".to_string());
            }
            Ok(metadata) if !metadata.is_file() => {
                return Err("knowledge destination is not a file".to_string());
            }
            Ok(metadata) if metadata.len() > MAX_NOTE_BYTES as u64 => {
                return Err("knowledge content exceeds 2 MiB".to_string());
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
        Ok(Self(destination))
    }
}

struct NoteParentDir(PathBuf);

impl TryFrom<(&NoteDestination<'_>, bool, &str)> for NoteParentDir {
    type Error = String;

    fn try_from(
        (target, create, raw_path): (&NoteDestination<'_>, bool, &str),
    ) -> Result<Self, Self::Error> {
        match fs::symlink_metadata(target.root) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err("knowledge root cannot be a symlink".to_string());
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound && !create => {
                return Err(format!(
                    "knowledge note does not exist: {}",
                    raw_path.trim()
                ));
            }
            Err(_) if create => {}
            Err(error) => return Err(error.to_string()),
        }
        if create {
            vmux_path::PrivateDirEnsured::try_from(target.root)
                .map(|_| ())
                .map_err(|error| error.to_string())?;
        }
        let canonical_root = target
            .root
            .canonicalize()
            .map_err(|error| error.to_string())?;
        let mut parent = canonical_root.clone();
        for component in &target.note.parents {
            parent.push(component);
            match fs::symlink_metadata(&parent) {
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    return Err("knowledge path cannot traverse a symlink".to_string());
                }
                Ok(metadata) if !metadata.is_dir() => {
                    return Err("knowledge parent path is not a directory".to_string());
                }
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound && create => {
                    fs::create_dir(&parent).map_err(|error| error.to_string())?;
                    vmux_path::FileModeSet::try_from((
                        parent.as_path(),
                        vmux_path::SecurePath::PRIVATE_DIR_MODE,
                    ))
                    .map(|_| ())
                    .map_err(|error| error.to_string())?;
                }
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
        Ok(Self(parent))
    }
}

struct NotePath {
    parents: Vec<OsString>,
    file_name: OsString,
}

impl TryFrom<(Option<&str>, &str)> for NotePath {
    type Error = String;

    fn try_from((requested, title): (Option<&str>, &str)) -> Result<Self, Self::Error> {
        let relative = match requested.map(str::trim).filter(|path| !path.is_empty()) {
            Some(path) => PathBuf::from(path),
            None => {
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
                let trimmed = slug.trim_matches('-');
                let stem = if trimmed.is_empty() { "note" } else { trimmed };
                PathBuf::from("projects").join(format!("{stem}.md"))
            }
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
        if !KNOWLEDGE_SECTIONS.contains(&section.as_ref()) {
            return Err(
                "knowledge path must start with skills, memories, projects, meetings, or handbook"
                    .to_string(),
            );
        }
        if !bool::from(MarkdownPath(&relative)) {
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
}

#[derive(Clone, Copy)]
pub(super) struct MarkdownPath<'a>(pub(super) &'a Path);

impl From<MarkdownPath<'_>> for bool {
    fn from(path: MarkdownPath<'_>) -> Self {
        let Some(extension) = path.0.extension().and_then(|value| value.to_str()) else {
            return false;
        };
        for candidate in MARKDOWN_EXTENSIONS {
            if extension.eq_ignore_ascii_case(candidate) {
                return true;
            }
        }
        false
    }
}

pub struct SkillsDir(pub PathBuf);

impl From<PathBuf> for SkillsDir {
    fn from(path: PathBuf) -> Self {
        Self(path)
    }
}

impl From<&Path> for SkillsDir {
    fn from(path: &Path) -> Self {
        Self(path.to_path_buf())
    }
}

impl From<SkillsDir> for PathBuf {
    fn from(dir: SkillsDir) -> Self {
        dir.0
    }
}

impl From<&SkillsDir> for Vec<PathBuf> {
    fn from(dir: &SkillsDir) -> Self {
        let Ok(entries) = fs::read_dir(&dir.0) else {
            return Self::new();
        };
        let mut skills = Self::new();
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
}

impl From<&SkillsDir> for String {
    fn from(dir: &SkillsDir) -> Self {
        let mut files = Vec::<PathBuf>::from(SkillTree(&dir.0));
        files.truncate(MAX_SKILLS);
        if files.is_empty() {
            return Self::new();
        }

        let mut prompt = Self::from(
            "vmux Knowledge skill instructions are already loaded below for this conversation. Apply them directly. Do not read their SKILL.md files again unless explicitly asked to refresh.\n",
        );

        let mut embedded = 0usize;
        for path in files {
            let remaining = MAX_EMBEDDED_BYTES.saturating_sub(embedded);
            if remaining == 0 {
                break;
            }
            let Ok(body) =
                String::try_from(vmux_path::BoundedRegular(path.as_ref(), remaining as u64))
            else {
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

impl From<SkillTree<'_>> for Vec<PathBuf> {
    fn from(tree: SkillTree<'_>) -> Self {
        let mut files = Self::new();
        let mut stack = vec![tree.0.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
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
                    stack.push(path);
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
        files.sort();
        files
    }
}

#[cfg(test)]
mod tests {
    use super::super::memories::ExternalMemories;
    use super::*;
    use crate::MarkdownMetadata;
    #[cfg(unix)]
    use std::ffi::CString;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    use vmux_test::TempDir;

    #[test]
    fn writes_private_markdown_note_under_projects_by_default() {
        let temp = TempDir::new("vmux-knowledge-vault").unwrap();
        let path =
            WrittenVaultNote::try_from((temp.path(), None, "YC Startup School", "Useful content"))
                .unwrap()
                .0;
        let source = fs::read_to_string(&path).unwrap();

        assert_eq!(
            path,
            temp.path()
                .canonicalize()
                .unwrap()
                .join("projects/yc-startup-school.md")
        );
        assert_eq!(
            MarkdownMetadata::from(source.as_str()).title,
            "YC Startup School"
        );
        assert!(source.ends_with("Useful content\n"));
    }

    #[test]
    fn rejects_knowledge_path_escape_and_non_markdown_files() {
        let temp = TempDir::new("vmux-knowledge-vault").unwrap();
        let vault = Vault::from(temp.path());

        assert!(
            WrittenVaultNote::try_from((
                vault.root.as_path(),
                Some("../outside.md"),
                "Title",
                "Body",
            ))
            .is_err()
        );
        assert!(
            WrittenVaultNote::try_from((
                vault.root.as_path(),
                Some("projects/note.txt"),
                "Title",
                "Body",
            ))
            .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinks_inside_knowledge_root() {
        let temp = TempDir::new("vmux-knowledge-vault").unwrap();
        let outside = TempDir::new("vmux-knowledge-outside").unwrap();
        temp.create_dir("projects").unwrap();
        symlink(outside.path(), temp.path().join("projects/linked")).unwrap();

        assert!(
            WrittenVaultNote::try_from((
                temp.path(),
                Some("projects/linked/note.md"),
                "Title",
                "Body",
            ))
            .is_err()
        );
    }

    #[test]
    fn loads_sorted_skill_bodies_without_file_catalog() {
        let temp = TempDir::new("vmux-knowledge-vault").unwrap();
        let vault = Vault::from(temp.path());
        let skills = PathBuf::from(SkillsDir::from(VaultIo(&vault.root)));
        let beta = skills.join("beta");
        let alpha = skills.join("alpha");
        fs::create_dir_all(&beta).unwrap();
        fs::create_dir_all(&alpha).unwrap();
        fs::write(beta.join("SKILL.md"), "# Beta").unwrap();
        fs::write(alpha.join("SKILL.md"), "# Alpha").unwrap();
        let prompt = String::from(&SkillsDir::from(VaultIo(&vault.root)));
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
        let temp = TempDir::new("vmux-knowledge-vault").unwrap();
        let claude = temp.join("claude-projects");
        let codex = temp.join("codex-memories");
        let extensions = temp.join("codex-extensions");
        let destination = temp.join("knowledge-memories");
        temp.write_file("claude-projects/project-a/memory/MEMORY.md", "claude index")
            .unwrap();
        temp.write_file(
            "claude-projects/project-a/memory/nested/topic.md",
            "claude topic",
        )
        .unwrap();
        temp.write_file("claude-projects/project-a/memory/ignored.json", "ignored")
            .unwrap();
        temp.write_file("codex-memories/durable.md", "codex durable")
            .unwrap();
        temp.write_file("codex-extensions/chronicle/recent.mdx", "chronicle")
            .unwrap();
        let external = ExternalMemories {
            destination: destination.clone(),
            claude_projects: claude.clone(),
            codex_memories: codex,
            codex_extensions: extensions,
        };

        assert_eq!(usize::try_from(&external).unwrap(), 4);
        assert_eq!(
            fs::read_to_string(destination.join("claude/projects/project-a/MEMORY.md")).unwrap(),
            "claude index"
        );
        assert_eq!(
            fs::read_to_string(destination.join("codex/local/durable.md")).unwrap(),
            "codex durable"
        );
        let migrated = destination.join("claude/projects/project-a/MEMORY.md");
        fs::write(&migrated, "vmux edit").unwrap();
        fs::write(claude.join("project-a/memory/MEMORY.md"), "source edit").unwrap();
        assert_eq!(usize::try_from(&external).unwrap(), 0);
        assert_eq!(fs::read_to_string(migrated).unwrap(), "vmux edit");
    }

    #[test]
    fn embeds_every_migrated_memory_in_sorted_order() {
        let temp = TempDir::new("vmux-knowledge-vault").unwrap();
        let vault = Vault::from(temp.path());
        let memories = PathBuf::from(MemoriesDir::from(VaultIo(&vault.root)));
        fs::create_dir_all(memories.join("nested")).unwrap();
        fs::write(memories.join("z.md"), "Zulu").unwrap();
        fs::write(memories.join("nested/a.markdown"), "Alpha").unwrap();
        let prompt = String::from(&MemoriesDir::from(VaultIo(&vault.root)));
        assert!(prompt.find("nested/a.markdown").unwrap() < prompt.find("z.md").unwrap());
        assert!(prompt.contains("Alpha"));
        assert!(prompt.contains("Zulu"));
    }

    #[test]
    fn patch_note_rejects_oversized_existing_file() {
        let temp = TempDir::new("vmux-knowledge-vault").unwrap();
        let vault = Vault::from(temp.path());
        EnsuredVault::try_from(VaultIo(&vault.root)).unwrap();
        let path = vault.root.join("projects/big.md");
        let oversized = vec![b'a'; MAX_NOTE_BYTES + 16];
        fs::write(&path, oversized).unwrap();

        let err = PatchedVaultNote::try_from((
            vault.root.as_path(),
            "projects/big.md",
            None,
            "append",
            false,
        ))
        .err()
        .unwrap();
        assert!(err.contains("2 MiB"));
    }

    #[cfg(unix)]
    #[test]
    fn skips_oversized_and_fifo_skills_memories_and_snapshots() {
        let temp = TempDir::new("vmux-knowledge-vault").unwrap();
        let vault = Vault::from(temp.path());
        let skills = PathBuf::from(SkillsDir::from(VaultIo(&vault.root)));
        fs::create_dir_all(skills.join("huge")).unwrap();
        fs::create_dir_all(skills.join("ok")).unwrap();
        fs::write(skills.join("huge/SKILL.md"), "x".repeat(30_000)).unwrap();
        fs::write(skills.join("ok/SKILL.md"), "# Ok").unwrap();
        let prompt = String::from(&SkillsDir::from(VaultIo(&vault.root)));
        assert!(prompt.contains("# Ok"));
        assert!(!prompt.contains("huge"));

        let fifo = temp.path().join("fifo.md");
        let c_fifo = CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(String::try_from(vmux_path::BoundedRegular(fifo.as_ref(), 1024)).is_err());
        let snapshot = super::super::snapshot::RawSnapshot::try_from(temp.path()).unwrap();
        assert!(snapshot.files.iter().all(|file| file.path != fifo));
    }
}
