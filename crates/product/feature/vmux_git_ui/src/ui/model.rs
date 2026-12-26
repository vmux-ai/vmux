use vmux_git::event::{FileStatus, GitPathChange};
use vmux_ui::i18n::translate;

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

pub(super) struct PathChangeBadge {
    pub(super) code: &'static str,
    pub(super) class: &'static str,
}

impl From<GitPathChange> for PathChangeBadge {
    fn from(change: GitPathChange) -> Self {
        match change {
            GitPathChange::Added => Self {
                code: "A",
                class: "text-success",
            },
            GitPathChange::Modified => Self {
                code: "M",
                class: "text-warning",
            },
            GitPathChange::Deleted => Self {
                code: "D",
                class: "text-destructive",
            },
            GitPathChange::Renamed => Self {
                code: "R",
                class: "text-warning",
            },
            GitPathChange::Copied => Self {
                code: "C",
                class: "text-success",
            },
            GitPathChange::TypeChanged => Self {
                code: "T",
                class: "text-warning",
            },
            GitPathChange::Unmerged => Self {
                code: "!",
                class: "text-destructive",
            },
        }
    }
}
