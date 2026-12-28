use std::path::Path;

use vmux_ui::i18n::translate;

use crate::event::{FileStatus, PathChange};

pub(super) struct FileStatusBadge {
    pub(super) label: String,
    pub(super) code: &'static str,
    pub(super) class: &'static str,
}

impl From<FileStatus> for FileStatusBadge {
    fn from(status: FileStatus) -> Self {
        match status {
            FileStatus::Clean => Self {
                label: translate("git-status-clean"),
                code: "·",
                class: "text-muted-foreground",
            },
            FileStatus::Modified => Self {
                label: translate("git-status-modified"),
                code: "M",
                class: "text-warning",
            },
            FileStatus::Staged => Self {
                label: translate("git-status-staged"),
                code: "A",
                class: "text-success",
            },
            FileStatus::StagedModified => Self {
                label: translate("git-status-staged-modified"),
                code: "M",
                class: "text-success",
            },
            FileStatus::Untracked => Self {
                label: translate("git-status-untracked"),
                code: "U",
                class: "text-warning",
            },
            FileStatus::Deleted => Self {
                label: translate("git-status-deleted"),
                code: "D",
                class: "text-destructive",
            },
            FileStatus::Conflicted => Self {
                label: translate("git-status-conflict"),
                code: "!",
                class: "text-destructive",
            },
        }
    }
}

pub(super) struct FileEntryPath<'a> {
    pub(super) name: &'a str,
    pub(super) parent: &'a str,
}

impl<'a> From<&'a str> for FileEntryPath<'a> {
    fn from(path: &'a str) -> Self {
        match path.rsplit_once('/') {
            Some((parent, name)) => Self { name, parent },
            None => Self {
                name: path,
                parent: "",
            },
        }
    }
}

pub(super) struct AbsoluteEntryPath(pub(super) String);

impl From<(&str, &str)> for AbsoluteEntryPath {
    fn from((root, path): (&str, &str)) -> Self {
        if root.is_empty() || path.is_empty() {
            return Self(String::new());
        }
        Self(Path::new(root).join(path).to_string_lossy().into_owned())
    }
}

pub(super) struct PathChangeBadge {
    pub(super) code: &'static str,
    pub(super) class: &'static str,
}

impl From<PathChange> for PathChangeBadge {
    fn from(change: PathChange) -> Self {
        match change {
            PathChange::Added => Self {
                code: "A",
                class: "text-success",
            },
            PathChange::Modified => Self {
                code: "M",
                class: "text-warning",
            },
            PathChange::Deleted => Self {
                code: "D",
                class: "text-destructive",
            },
            PathChange::Renamed => Self {
                code: "R",
                class: "text-warning",
            },
            PathChange::Copied => Self {
                code: "C",
                class: "text-success",
            },
            PathChange::TypeChanged => Self {
                code: "T",
                class: "text-warning",
            },
            PathChange::Unmerged => Self {
                code: "!",
                class: "text-destructive",
            },
        }
    }
}
