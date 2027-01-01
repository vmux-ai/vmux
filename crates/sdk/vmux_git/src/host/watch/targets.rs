use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[cfg(any(feature = "ui", test))]
use bevy_ecs::prelude::Entity;
use serde::{Deserialize, Serialize};
#[cfg(any(feature = "ui", test))]
use vmux_job::worker::CancelToken;
use vmux_path::{LexicalPath, PathIdentity};

use crate::core::repository::RepoRelativePath;

#[cfg(test)]
use super::super::repository::Repository;
#[cfg(any(feature = "ui", test))]
use super::super::repository::{CommandText, GitError};
use super::super::worktree::RepoInfo;
use super::WatchDirty;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(in crate::host) struct GitWatchTarget {
    pub(super) path: PathBuf,
    pub(super) recursive: bool,
    pub(super) kind: GitWatchKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(super) enum GitWatchKind {
    Worktree,
    Metadata,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct GitWatchSubscription {
    #[cfg(any(feature = "ui", test))]
    pub(super) repo_root: PathBuf,
    pub(super) targets: Vec<GitWatchTarget>,
}

#[cfg(test)]
impl GitWatchTarget {
    pub(super) fn for_checkout(file: &Path) -> Result<(PathBuf, Vec<Self>), GitError> {
        let repository = Repository::try_from(file)?;
        let subscription = GitWatchSubscription::try_from(repository.0.as_path())?;
        Ok((subscription.repo_root, subscription.targets))
    }
}

impl From<(&Path, Option<&RepoInfo>)> for GitWatchSubscription {
    fn from((path, info): (&Path, Option<&RepoInfo>)) -> Self {
        let Some(info) = info else {
            return Self {
                #[cfg(any(feature = "ui", test))]
                repo_root: PathBuf::from(PathIdentity::from(LexicalPath(path))),
                targets: vec![GitWatchTarget {
                    path: PathBuf::from(PathIdentity::from(LexicalPath(path))),
                    recursive: true,
                    kind: GitWatchKind::Worktree,
                }],
            };
        };
        let repo_root = info.repo_root.clone();
        let git_dir = info.git_dir.clone();
        let common_dir = info.common_dir.clone();
        let mut targets = vec![
            GitWatchTarget {
                path: repo_root.clone(),
                recursive: true,
                kind: GitWatchKind::Worktree,
            },
            GitWatchTarget {
                path: git_dir.clone(),
                recursive: false,
                kind: GitWatchKind::Metadata,
            },
        ];
        if common_dir != git_dir {
            targets.push(GitWatchTarget {
                path: common_dir.clone(),
                recursive: false,
                kind: GitWatchKind::Metadata,
            });
        }
        targets.push(GitWatchTarget {
            path: common_dir.join("refs"),
            recursive: true,
            kind: GitWatchKind::Metadata,
        });
        if let Some(worktrees) = &info.worktrees_dir {
            targets.push(GitWatchTarget {
                path: worktrees.clone(),
                recursive: true,
                kind: GitWatchKind::Metadata,
            });
        }
        Self {
            #[cfg(any(feature = "ui", test))]
            repo_root,
            targets,
        }
    }
}

impl From<(&GitWatchTarget, &Path)> for WatchDirty {
    fn from((target, changed): (&GitWatchTarget, &Path)) -> Self {
        let matches = changed == target.path
            || if target.recursive {
                changed.starts_with(&target.path)
            } else {
                changed.parent() == Some(target.path.as_path())
            };
        if !matches {
            return Self(false);
        }
        Self(match target.kind {
            GitWatchKind::Metadata => !changed
                .file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with(".lock")),
            GitWatchKind::Worktree => {
                changed
                    .strip_prefix(&target.path)
                    .ok()
                    .is_none_or(|relative| {
                        !relative
                            .components()
                            .any(|component| component.as_os_str() == ".git")
                    })
            }
        })
    }
}

impl From<(&GitWatchTarget, &Path, GitWatchKind)> for WatchDirty {
    fn from((target, changed, kind): (&GitWatchTarget, &Path, GitWatchKind)) -> Self {
        if target.kind != kind || !Self::from((target, changed)).0 {
            return Self(false);
        }
        if matches!(
            target.path.file_name().and_then(|name| name.to_str()),
            Some("refs" | "worktrees")
        ) {
            return Self(true);
        }
        Self(matches!(
            changed.file_name().and_then(|name| name.to_str()),
            Some("HEAD" | "packed-refs" | "refs" | "worktrees")
        ))
    }
}

#[cfg(any(feature = "ui", test))]
impl TryFrom<&Path> for GitWatchSubscription {
    type Error = GitError;

    fn try_from(root: &Path) -> Result<Self, Self::Error> {
        let cancel = CancelToken::default();
        let read_path = |argument: &str| -> Result<PathBuf, GitError> {
            let (stdout, stderr, ok) =
                CommandText::try_from((root, ["rev-parse", argument].as_slice(), &cancel))?.0;
            if !ok {
                return Err(GitError::from((stdout.as_str(), stderr.as_str())));
            }
            let value = stdout.strip_suffix('\n').unwrap_or(&stdout);
            if value.is_empty() {
                return Err(GitError("missing git directory".into()));
            }
            let path = PathBuf::from(value);
            let path = if path.is_absolute() {
                path
            } else {
                root.join(path)
            };
            Ok(PathBuf::from(PathIdentity::from(&path)))
        };
        let git_dir = read_path("--absolute-git-dir")?;
        let common_dir = read_path("--git-common-dir")?;
        let mut targets = vec![
            GitWatchTarget {
                path: PathBuf::from(PathIdentity::from(root)),
                recursive: true,
                kind: GitWatchKind::Worktree,
            },
            GitWatchTarget {
                path: git_dir.clone(),
                recursive: false,
                kind: GitWatchKind::Metadata,
            },
        ];
        if common_dir != git_dir {
            targets.push(GitWatchTarget {
                path: common_dir.clone(),
                recursive: false,
                kind: GitWatchKind::Metadata,
            });
        }
        targets.push(GitWatchTarget {
            path: common_dir.join("refs"),
            recursive: true,
            kind: GitWatchKind::Metadata,
        });
        let worktrees = common_dir.join("worktrees");
        if worktrees.is_dir() {
            targets.push(GitWatchTarget {
                path: worktrees,
                recursive: true,
                kind: GitWatchKind::Metadata,
            });
        }
        Ok(Self {
            repo_root: root.to_path_buf(),
            targets,
        })
    }
}

#[cfg(any(feature = "ui", test))]
type RelevanceEntry = (HashSet<PathBuf>, HashSet<Entity>, HashSet<PathBuf>);

#[cfg(not(any(feature = "ui", test)))]
type RelevanceEntry = (HashSet<PathBuf>, HashSet<PathBuf>);

#[derive(Clone, Default)]
pub(super) struct GitWatchRelevanceBatch(pub(super) HashMap<PathBuf, RelevanceEntry>);

#[derive(Clone, Default)]
pub(super) struct GitWatchRelevanceOutput {
    #[cfg(any(feature = "ui", test))]
    pub(super) entities: HashMap<Entity, HashSet<PathBuf>>,
    pub(super) repo_info: HashSet<PathBuf>,
}

#[cfg(any(feature = "ui", test))]
impl<'a> Extend<(Entity, &'a [GitWatchTarget], &'a HashSet<PathBuf>)> for GitWatchRelevanceBatch {
    fn extend<T: IntoIterator<Item = (Entity, &'a [GitWatchTarget], &'a HashSet<PathBuf>)>>(
        &mut self,
        iter: T,
    ) {
        for (entity, targets, changed) in iter {
            for target in targets {
                if target.kind != GitWatchKind::Worktree {
                    continue;
                }
                let matching = changed
                    .iter()
                    .filter(|path| WatchDirty::from((target, path.as_path())).0)
                    .cloned()
                    .collect::<Vec<_>>();
                if matching.is_empty() {
                    continue;
                }
                let root = self.0.entry(target.path.clone()).or_default();
                root.0.extend(matching);
                root.1.insert(entity);
            }
        }
    }
}

impl<'a> Extend<(&'a Path, &'a [GitWatchTarget], &'a HashSet<PathBuf>)> for GitWatchRelevanceBatch {
    fn extend<T: IntoIterator<Item = (&'a Path, &'a [GitWatchTarget], &'a HashSet<PathBuf>)>>(
        &mut self,
        iter: T,
    ) {
        for (path, targets, changed) in iter {
            for target in targets {
                if target.kind != GitWatchKind::Worktree {
                    continue;
                }
                let matching = changed
                    .iter()
                    .filter(|changed_path| WatchDirty::from((target, changed_path.as_path())).0)
                    .cloned()
                    .collect::<Vec<_>>();
                if matching.is_empty() {
                    continue;
                }
                let root = self.0.entry(target.path.clone()).or_default();
                root.0.extend(matching);
                #[cfg(any(feature = "ui", test))]
                root.2.insert(path.to_path_buf());
                #[cfg(not(any(feature = "ui", test)))]
                root.1.insert(path.to_path_buf());
            }
        }
    }
}

impl From<GitWatchRelevanceBatch> for GitWatchRelevanceOutput {
    fn from(batch: GitWatchRelevanceBatch) -> Self {
        let mut output = Self::default();
        for (root, candidates) in batch.0 {
            if !bool::from(RepoRelativePath(
                &root,
                candidates.0.iter().map(PathBuf::as_path),
            )) {
                continue;
            }
            #[cfg(any(feature = "ui", test))]
            {
                for entity in candidates.1 {
                    output
                        .entities
                        .entry(entity)
                        .or_default()
                        .insert(root.clone());
                }
                output.repo_info.extend(candidates.2);
            }
            #[cfg(not(any(feature = "ui", test)))]
            output.repo_info.extend(candidates.1);
        }
        output
    }
}

impl From<&GitWatchRelevanceBatch> for GitWatchRelevanceOutput {
    fn from(batch: &GitWatchRelevanceBatch) -> Self {
        let mut output = Self::default();
        #[cfg(any(feature = "ui", test))]
        for (root, candidates) in &batch.0 {
            for entity in &candidates.1 {
                output
                    .entities
                    .entry(*entity)
                    .or_default()
                    .insert(root.clone());
            }
            output.repo_info.extend(candidates.2.iter().cloned());
        }
        #[cfg(not(any(feature = "ui", test)))]
        for candidates in batch.0.values() {
            output.repo_info.extend(candidates.1.iter().cloned());
        }
        output
    }
}
