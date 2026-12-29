use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[cfg(any(feature = "ui", test))]
use bevy_ecs::prelude::Entity;
use vmux_path::PathIdentity;

use crate::core::repository::RepoRelativePath;

#[cfg(test)]
use super::super::repository::Repository;
#[cfg(any(feature = "ui", test))]
use super::super::repository::{GitCommand, GitError};
use super::super::worktree::RepoInfo;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(in crate::host) struct GitWatchTarget {
    pub(super) path: PathBuf,
    pub(super) recursive: bool,
    pub(super) kind: GitWatchKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum GitWatchKind {
    Worktree,
    Metadata,
}

#[cfg(any(feature = "ui", test))]
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct GitWatchSubscription {
    pub(super) repo_root: PathBuf,
    pub(super) targets: Vec<GitWatchTarget>,
}

impl GitWatchTarget {
    #[cfg(test)]
    pub(super) fn for_checkout(file: &Path) -> Result<(PathBuf, Vec<Self>), GitError> {
        let repository = Repository::discover(file)?;
        let subscription = GitWatchSubscription::read(&repository.0)?;
        Ok((subscription.repo_root, subscription.targets))
    }

    pub(super) fn for_repo_info(path: &Path, info: Option<&RepoInfo>) -> Vec<Self> {
        let Some(info) = info else {
            return vec![Self {
                path: PathBuf::from(PathIdentity::lexical(path)),
                recursive: true,
                kind: GitWatchKind::Worktree,
            }];
        };
        let repo_root = info.repo_root.clone();
        let git_dir = info.git_dir.clone();
        let common_dir = info.common_dir.clone();
        let mut targets = vec![
            Self {
                path: repo_root,
                recursive: true,
                kind: GitWatchKind::Worktree,
            },
            Self {
                path: git_dir.clone(),
                recursive: false,
                kind: GitWatchKind::Metadata,
            },
        ];
        if common_dir != git_dir {
            targets.push(Self {
                path: common_dir.clone(),
                recursive: false,
                kind: GitWatchKind::Metadata,
            });
        }
        targets.push(Self {
            path: common_dir.join("refs"),
            recursive: true,
            kind: GitWatchKind::Metadata,
        });
        if let Some(worktrees) = &info.worktrees_dir {
            targets.push(Self {
                path: worktrees.clone(),
                recursive: true,
                kind: GitWatchKind::Metadata,
            });
        }
        targets
    }

    #[cfg(any(feature = "ui", test))]
    fn resolve_path(root: &Path, value: &str) -> PathBuf {
        let path = PathBuf::from(value);
        let path = if path.is_absolute() {
            path
        } else {
            root.join(path)
        };
        PathBuf::from(PathIdentity::resolve(&path))
    }

    pub(super) fn is_lock_path(path: &Path) -> bool {
        path.file_name()
            .is_some_and(|name| name.to_string_lossy().ends_with(".lock"))
    }

    pub(super) fn matches(&self, changed: &Path) -> bool {
        let matches = changed == self.path
            || if self.recursive {
                changed.starts_with(&self.path)
            } else {
                changed.parent() == Some(self.path.as_path())
            };
        if !matches {
            return false;
        }
        match self.kind {
            GitWatchKind::Metadata => !Self::is_lock_path(changed),
            GitWatchKind::Worktree => {
                changed
                    .strip_prefix(&self.path)
                    .ok()
                    .is_none_or(|relative| {
                        !relative
                            .components()
                            .any(|component| component.as_os_str() == ".git")
                    })
            }
        }
    }

    pub(super) fn branches_changed(&self, changed: &Path) -> bool {
        if self.kind != GitWatchKind::Metadata || !self.matches(changed) {
            return false;
        }
        if matches!(
            self.path.file_name().and_then(|name| name.to_str()),
            Some("refs" | "worktrees")
        ) {
            return true;
        }
        matches!(
            changed.file_name().and_then(|name| name.to_str()),
            Some("HEAD" | "packed-refs" | "refs" | "worktrees")
        )
    }
}

#[cfg(any(feature = "ui", test))]
impl GitWatchSubscription {
    pub(crate) fn read(root: &Path) -> Result<Self, GitError> {
        let git_dir = Self::read_path(root, "--absolute-git-dir")?;
        let common_dir = Self::read_path(root, "--git-common-dir")?;
        let mut targets = vec![
            GitWatchTarget {
                path: PathBuf::from(PathIdentity::resolve(root)),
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

    fn read_path(root: &Path, argument: &str) -> Result<PathBuf, GitError> {
        let (stdout, stderr, ok) = GitCommand::run(root, &["rev-parse", argument])?;
        if !ok {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        let value = stdout.strip_suffix('\n').unwrap_or(&stdout);
        if value.is_empty() {
            return Err(GitError("missing git directory".into()));
        }
        Ok(GitWatchTarget::resolve_path(root, value))
    }
}

#[derive(Clone, Default)]
pub(super) struct GitWatchRelevanceBatch(HashMap<PathBuf, GitWatchRelevanceRoot>);

#[derive(Clone, Default)]
struct GitWatchRelevanceRoot {
    changed: HashSet<PathBuf>,
    #[cfg(any(feature = "ui", test))]
    entities: HashSet<Entity>,
    repo_info: HashSet<PathBuf>,
}

#[derive(Clone, Default)]
pub(super) struct GitWatchRelevanceOutput {
    #[cfg(any(feature = "ui", test))]
    pub(super) entities: HashMap<Entity, HashSet<PathBuf>>,
    pub(super) repo_info: HashSet<PathBuf>,
}

impl GitWatchRelevanceBatch {
    #[cfg(any(feature = "ui", test))]
    pub(super) fn add_entity(
        &mut self,
        entity: Entity,
        targets: &[GitWatchTarget],
        changed: &HashSet<PathBuf>,
    ) {
        for target in targets {
            if target.kind != GitWatchKind::Worktree {
                continue;
            }
            let matching = changed
                .iter()
                .filter(|path| target.matches(path))
                .cloned()
                .collect::<Vec<_>>();
            if matching.is_empty() {
                continue;
            }
            let root = self.0.entry(target.path.clone()).or_default();
            root.changed.extend(matching);
            root.entities.insert(entity);
        }
    }

    pub(super) fn add_repo_info(
        &mut self,
        path: &Path,
        targets: &[GitWatchTarget],
        changed: &HashSet<PathBuf>,
    ) {
        for target in targets {
            if target.kind != GitWatchKind::Worktree {
                continue;
            }
            let matching = changed
                .iter()
                .filter(|path| target.matches(path))
                .cloned()
                .collect::<Vec<_>>();
            if matching.is_empty() {
                continue;
            }
            let root = self.0.entry(target.path.clone()).or_default();
            root.changed.extend(matching);
            root.repo_info.insert(path.to_path_buf());
        }
    }

    pub(super) fn read(self) -> GitWatchRelevanceOutput {
        let mut output = GitWatchRelevanceOutput::default();
        for (root, candidates) in self.0 {
            if !RepoRelativePath(&root)
                .has_unignored_changes(candidates.changed.iter().map(PathBuf::as_path))
            {
                continue;
            }
            #[cfg(any(feature = "ui", test))]
            for entity in candidates.entities {
                output
                    .entities
                    .entry(entity)
                    .or_default()
                    .insert(root.clone());
            }
            output.repo_info.extend(candidates.repo_info);
        }
        output
    }

    pub(super) fn all(&self) -> GitWatchRelevanceOutput {
        let mut output = GitWatchRelevanceOutput::default();
        #[cfg(any(feature = "ui", test))]
        for (root, candidates) in &self.0 {
            for entity in &candidates.entities {
                output
                    .entities
                    .entry(*entity)
                    .or_default()
                    .insert(root.clone());
            }
            output
                .repo_info
                .extend(candidates.repo_info.iter().cloned());
        }
        #[cfg(not(any(feature = "ui", test)))]
        for candidates in self.0.values() {
            output
                .repo_info
                .extend(candidates.repo_info.iter().cloned());
        }
        output
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
