use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{AgentConfigPaths, ReadConfigFn};
use crate::platform::{CreatedSymlink, SUPPORTS_SYMLINKS};

pub(super) type SyncClaudeSkills<'a> = Box<dyn FnOnce(&Path, &[PathBuf]) -> io::Result<()> + 'a>;

impl<'a> From<&'a AgentConfigPaths> for SyncClaudeSkills<'a> {
    fn from(paths: &'a AgentConfigPaths) -> Self {
        Box::new(move |skills_root, skills| {
            if !SUPPORTS_SYMLINKS {
                return Ok(());
            }
            let destination = paths.claude_skills.as_path();
            fs::create_dir_all(destination)?;
            let desired = skills.iter().cloned().collect::<HashSet<_>>();
            for entry in fs::read_dir(destination)?.flatten() {
                if !entry.file_type().is_ok_and(|kind| kind.is_symlink()) {
                    continue;
                }
                let Ok(target) = fs::read_link(entry.path()) else {
                    continue;
                };
                let target = if target.is_absolute() {
                    target
                } else {
                    destination.join(target)
                };
                if target.starts_with(skills_root) && !desired.contains(&target) {
                    fs::remove_file(entry.path())?;
                }
            }
            for skill in skills {
                let Some(name) = skill.file_name() else {
                    continue;
                };
                let link = destination.join(name);
                match fs::symlink_metadata(&link) {
                    Ok(_) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        let _ = CreatedSymlink::try_from((skill.as_path(), link.as_path()))?;
                    }
                    Err(error) => return Err(error),
                }
            }
            Ok(())
        })
    }
}

pub(super) type LinkInstructionsFn = Box<dyn FnOnce(&Path, &Path) -> io::Result<()>>;

impl From<&AgentConfigPaths> for LinkInstructionsFn {
    fn from(_: &AgentConfigPaths) -> Self {
        Box::new(|path, canonical| {
            if !SUPPORTS_SYMLINKS {
                return Ok(());
            }
            let empty_paths = AgentConfigPaths::default();
            match fs::symlink_metadata(path) {
                Ok(metadata) => {
                    if metadata.file_type().is_symlink() {
                        let target = fs::read_link(path)?;
                        let target = if target.is_absolute() {
                            target
                        } else {
                            path.parent().unwrap_or_else(|| Path::new("/")).join(target)
                        };
                        if target == canonical {
                            return Ok(());
                        }
                        tracing::warn!(
                            "vmux Knowledge: leaving existing symlink {} untouched (it points outside the Knowledge vault)",
                            path.display()
                        );
                        return Ok(());
                    }
                    let existing = ReadConfigFn::from(&empty_paths)(path)?;
                    if !existing.contains(AgentConfigPaths::KNOWLEDGE_START) {
                        tracing::warn!(
                            "vmux Knowledge: leaving existing {} untouched; edit {} to share it across agents",
                            path.display(),
                            canonical.display()
                        );
                        return Ok(());
                    }
                    if !canonical.exists() {
                        if let Some(parent) = canonical.parent() {
                            fs::create_dir_all(parent)?;
                        }
                        vmux_path::AtomicPublication::from((canonical, b"".as_slice())).result?;
                    }
                    if ReadConfigFn::from(&empty_paths)(canonical)?.is_empty() {
                        let leftover = MergeSectionFn::from(&empty_paths)(
                            &existing,
                            "",
                            AgentConfigPaths::KNOWLEDGE_START,
                            AgentConfigPaths::KNOWLEDGE_END,
                        )?;
                        let leftover = leftover.trim();
                        if !leftover.is_empty() {
                            vmux_path::AtomicPublication::from((
                                canonical,
                                format!("{leftover}\n").as_bytes(),
                            ))
                            .result?;
                        }
                    }
                    let mut backup = path.as_os_str().to_owned();
                    backup.push(".bak");
                    fs::rename(path, backup)?;
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    if ReadConfigFn::from(&empty_paths)(canonical)?.is_empty() {
                        return Ok(());
                    }
                    if let Some(parent) = path.parent() {
                        fs::create_dir_all(parent)?;
                    }
                }
                Err(error) => return Err(error),
            }
            CreatedSymlink::try_from((canonical, path)).map(|_| ())
        })
    }
}

pub(super) type MergeSectionFn = Box<dyn FnOnce(&str, &str, &str, &str) -> io::Result<String>>;

impl From<&AgentConfigPaths> for MergeSectionFn {
    fn from(_: &AgentConfigPaths) -> Self {
        Box::new(|existing, body, start_marker, end_marker| {
            let without_managed = match (existing.find(start_marker), existing.find(end_marker)) {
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
                _ => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("incomplete {start_marker} section"),
                    ));
                }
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
        })
    }
}

pub(super) type RedirectDirFn = Box<dyn FnOnce(&Path, &Path) -> io::Result<bool>>;

impl From<&AgentConfigPaths> for RedirectDirFn {
    fn from(_: &AgentConfigPaths) -> Self {
        Box::new(|path, target| {
            if !SUPPORTS_SYMLINKS {
                return Ok(false);
            }
            fs::create_dir_all(target)?;
            match fs::symlink_metadata(path) {
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    let link = fs::read_link(path)?;
                    let link = if link.is_absolute() {
                        link
                    } else {
                        path.parent().unwrap_or_else(|| Path::new("/")).join(link)
                    };
                    if link == target {
                        return Ok(false);
                    }
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        format!("{} points to {}", path.display(), link.display()),
                    ));
                }
                Ok(metadata) if metadata.is_dir() => {
                    if fs::read_dir(path)?.next().is_some() {
                        return Ok(false);
                    }
                    fs::remove_dir(path)?;
                }
                Ok(_) => return Ok(false),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            CreatedSymlink::try_from((target, path)).map(|_| true)
        })
    }
}
