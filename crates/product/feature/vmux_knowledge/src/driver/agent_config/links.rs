use std::io;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::collections::HashSet;
#[cfg(unix)]
use std::os::unix::fs::symlink;

use super::AgentConfigPaths;

impl AgentConfigPaths {
    #[cfg(unix)]
    pub(super) fn link_instructions(path: &Path, canonical: &Path) -> io::Result<()> {
        match std::fs::symlink_metadata(path) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    if Self::symlink_points_to(path, canonical)? {
                        return Ok(());
                    }
                    bevy::log::warn!(
                        "vmux Knowledge: leaving existing symlink {} untouched (it points outside the Knowledge vault)",
                        path.display()
                    );
                    return Ok(());
                }
                let existing = Self::read_optional(path)?;
                if !existing.contains(Self::KNOWLEDGE_START) {
                    bevy::log::warn!(
                        "vmux Knowledge: leaving existing {} untouched; edit {} to share it across agents",
                        path.display(),
                        canonical.display()
                    );
                    return Ok(());
                }
                Self::ensure_canonical(canonical)?;
                Self::seed_canonical(canonical, &existing)?;
                Self::back_up(path)?;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if Self::read_optional(canonical)?.is_empty() {
                    return Ok(());
                }
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
            }
            Err(error) => return Err(error),
        }
        symlink(canonical, path)
    }

    #[cfg(not(unix))]
    pub(super) fn link_instructions(_path: &Path, _canonical: &Path) -> io::Result<()> {
        Ok(())
    }

    #[cfg(unix)]
    fn ensure_canonical(canonical: &Path) -> io::Result<()> {
        if canonical.exists() {
            return Ok(());
        }
        if let Some(parent) = canonical.parent() {
            std::fs::create_dir_all(parent)?;
        }
        vmux_path::AtomicFile::write(canonical, b"")
    }

    #[cfg(unix)]
    fn symlink_points_to(path: &Path, canonical: &Path) -> io::Result<bool> {
        let target = std::fs::read_link(path)?;
        let target = if target.is_absolute() {
            target
        } else {
            path.parent().unwrap_or_else(|| Path::new("/")).join(target)
        };
        Ok(target == canonical)
    }

    #[cfg(unix)]
    fn seed_canonical(canonical: &Path, existing: &str) -> io::Result<()> {
        if !Self::read_optional(canonical)?.is_empty() {
            return Ok(());
        }
        let leftover =
            Self::merge_managed_section(existing, "", Self::KNOWLEDGE_START, Self::KNOWLEDGE_END)?;
        let leftover = leftover.trim();
        if leftover.is_empty() {
            return Ok(());
        }
        vmux_path::AtomicFile::write(canonical, format!("{leftover}\n").as_bytes())
    }

    #[cfg(unix)]
    fn back_up(path: &Path) -> io::Result<()> {
        let mut backup = path.as_os_str().to_owned();
        backup.push(".bak");
        std::fs::rename(path, backup)
    }

    pub(super) fn merge_managed_section(
        existing: &str,
        body: &str,
        start_marker: &str,
        end_marker: &str,
    ) -> io::Result<String> {
        let start = existing.find(start_marker);
        let end = existing.find(end_marker);
        if start.is_some() != end.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("incomplete {start_marker} section"),
            ));
        }
        let without_managed = match (start, end) {
            (Some(start), Some(end)) if end >= start => {
                let end = end + end_marker.len();
                let before = existing.get(..start).unwrap_or_default();
                let tail = existing.get(end..).unwrap_or_default();
                let after = tail.strip_prefix('\n').unwrap_or(tail);
                format!("{before}{after}")
            }
            (Some(_), Some(_)) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("invalid {start_marker} section"),
                ));
            }
            (None, None) => existing.to_string(),
            _ => unreachable!(),
        };
        if body.is_empty() {
            return Ok(without_managed);
        }
        let separator = if without_managed.is_empty() || without_managed.ends_with("\n\n") {
            ""
        } else if without_managed.ends_with('\n') {
            "\n"
        } else {
            "\n\n"
        };
        Ok(format!(
            "{without_managed}{separator}{start_marker}\n{}\n{end_marker}\n",
            body.trim_end()
        ))
    }

    #[cfg(unix)]
    pub(super) fn sync_claude_skills(
        destination: &Path,
        skills_root: &Path,
        skills: &[PathBuf],
    ) -> io::Result<()> {
        std::fs::create_dir_all(destination)?;
        let desired = skills.iter().cloned().collect::<HashSet<_>>();
        for entry in std::fs::read_dir(destination)?.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if !file_type.is_symlink() {
                continue;
            }
            let Ok(target) = std::fs::read_link(entry.path()) else {
                continue;
            };
            let target = if target.is_absolute() {
                target
            } else {
                destination.join(target)
            };
            if target.starts_with(skills_root) && !desired.contains(&target) {
                std::fs::remove_file(entry.path())?;
            }
        }
        for skill in skills {
            let Some(name) = skill.file_name() else {
                continue;
            };
            let link = destination.join(name);
            match std::fs::symlink_metadata(&link) {
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => symlink(skill, link)?,
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    #[cfg(unix)]
    pub(super) fn redirect_empty_directory(path: &Path, target: &Path) -> io::Result<()> {
        std::fs::create_dir_all(target)?;
        match std::fs::symlink_metadata(path) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                let link = std::fs::read_link(path)?;
                let link = if link.is_absolute() {
                    link
                } else {
                    path.parent().unwrap_or_else(|| Path::new("/")).join(link)
                };
                if link == target {
                    return Ok(());
                }
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("{} points to {}", path.display(), link.display()),
                ));
            }
            Ok(metadata) if metadata.is_dir() => {
                if std::fs::read_dir(path)?.next().is_some() {
                    return Ok(());
                }
                std::fs::remove_dir(path)?;
            }
            Ok(_) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        symlink(target, path)
    }

    #[cfg(not(unix))]
    pub(super) fn redirect_empty_directory(_path: &Path, _target: &Path) -> io::Result<()> {
        Ok(())
    }

    #[cfg(not(unix))]
    pub(super) fn sync_claude_skills(
        _destination: &Path,
        _skills_root: &Path,
        _skills: &[PathBuf],
    ) -> io::Result<()> {
        Ok(())
    }
}
