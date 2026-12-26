#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_api::address::{AddressCrumb, AddressIntent, AddressOption, PageAddress};
use vmux_ecs::event::space::ProjectActivateRequest;
use vmux_ui::components::page_address::{PageBreadcrumbs, PageToolbar, ToolbarControl};
use vmux_ui::components::status_bar::{StatusBar, StatusBarItem, StatusDotTone};
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::LineIcon;

use vmux_git::event::*;
use vmux_git::state::{GitBranchCheckout, GitBranchCollection, GitCatalogProgress, GitPanel};

#[component]
pub(super) fn RepositoryHeader(
    repository: GitRepositorySnapshot,
    focused_panel: GitPanel,
    selected_branch: String,
    selected_commit: String,
    can_push: bool,
    branch_checkout: Option<GitBranchCheckout>,
    commits_progress: GitCatalogProgress,
    viewed_count: usize,
    viewed_total: u32,
) -> Element {
    let address = HeaderAddress {
        repository: &repository,
        focused_panel,
        selected_branch: &selected_branch,
        selected_commit: &selected_commit,
        commits_progress,
    }
    .build();
    let toolbar = HeaderToolbar {
        repo_root: &repository.repo_root,
        focused_panel,
        can_push,
        branch_checkout,
        viewed_count,
        viewed_total,
    }
    .build();
    let picker_root = repository.repo_root.clone();
    let first_commit = repository
        .commits
        .first()
        .map(|commit| commit.sha.clone())
        .unwrap_or_default();
    rsx! {
        PageBreadcrumbs {
            state: address,
            onintent: move |intent| match intent {
                AddressIntent::GitBranch { reference } => {
                    let _ = send(&GitBranchSelectRequest { reference });
                }
                AddressIntent::GitCommit { commit } => {
                    let _ = send(&GitCommitSelectRequest { commit });
                }
                AddressIntent::GitCatalogNext { catalog } => {
                    let _ = send(&GitCatalogNextRequest { catalog });
                }
                AddressIntent::Section { id } => match id.as_str() {
                    "changes" => {
                        let _ = send(&GitPanelSelectRequest {
                            panel: GitPanel::Files,
                        });
                    }
                    "branches" => {
                        let _ = send(&GitBranchDiffSelectRequest);
                    }
                    "commits" if !first_commit.is_empty() => {
                        let _ = send(&GitCommitSelectRequest {
                            commit: first_commit.clone(),
                        });
                    }
                    "commits" => {
                        let _ = send(&GitPanelSelectRequest {
                            panel: GitPanel::Commits,
                        });
                    }
                    "stash" => {
                        let _ = send(&GitPanelSelectRequest {
                            panel: GitPanel::Stash,
                        });
                    }
                    "browse-project" => {
                        let _ = send(&GitRepositoryPickerRequest {
                            path: picker_root.clone(),
                        });
                    }
                    "local" | "remote" | "tags" => {
                        let collection = match id.as_str() {
                            "remote" => GitBranchCollection::Remote,
                            "tags" => GitBranchCollection::Tags,
                            _ => GitBranchCollection::Local,
                        };
                        let _ = send(&GitBranchCollectionSelectRequest { collection });
                    }
                    _ => {}
                },
                _ => {}
            },
        }
        PageToolbar { controls: toolbar }
    }
}

struct HeaderAddress<'a> {
    repository: &'a GitRepositorySnapshot,
    focused_panel: GitPanel,
    selected_branch: &'a str,
    selected_commit: &'a str,
    commits_progress: GitCatalogProgress,
}

impl HeaderAddress<'_> {
    fn build(&self) -> PageAddress {
        let git_url =
            vmux_git::GitPageUrl::from_path(std::path::Path::new(&self.repository.repo_root))
                .build()
                .unwrap_or_else(|| vmux_git::GIT_PAGE_URL.to_string());
        let current_page = AddressOption {
            label_key: "git-title".into(),
            icon: Some(vmux_api::BuiltinIcon::GitBranch),
            intent: Some(AddressIntent::Navigate { url: git_url }),
            ..Default::default()
        };
        let mut address = PageAddress {
            current: current_page.clone(),
            contextual: vec![
                current_page,
                AddressOption {
                    label_key: "editor-editor".into(),
                    icon: Some(vmux_api::BuiltinIcon::Code),
                    intent: Some(AddressIntent::Navigate {
                        url: "file://".to_string(),
                    }),
                    ..Default::default()
                },
            ],
            fixed: vec![self.panel_crumb()],
            ..Default::default()
        };
        let commit_crumb = CommitAddressCrumb {
            repository: self.repository,
            focused_panel: self.focused_panel,
            selected_commit: self.selected_commit,
            commits_progress: self.commits_progress,
        }
        .build();
        if let Some(crumb) = commit_crumb {
            address.fixed.push(crumb);
        }
        address
    }

    fn panel_crumb(&self) -> AddressCrumb {
        let root = std::path::Path::new(&self.repository.repo_root);
        let panel_label = match self.focused_panel {
            GitPanel::Files => "git-changes",
            GitPanel::Branches => "git-branch-changes",
            GitPanel::Commits => "git-commits",
            GitPanel::Stash => "git-stashes",
        };
        let selection = match self.focused_panel {
            GitPanel::Branches => Some(self.selected_branch),
            GitPanel::Commits => Some(self.selected_commit),
            GitPanel::Stash | GitPanel::Files => None,
        };
        let mut views = Vec::new();
        for (panel, label) in [
            (GitPanel::Files, "git-changes"),
            (GitPanel::Branches, "git-branch-changes"),
            (GitPanel::Commits, "git-commits"),
            (GitPanel::Stash, "git-stashes"),
        ] {
            let choice = match panel {
                GitPanel::Branches => Some(if self.selected_branch.is_empty() {
                    self.repository.branch.as_str()
                } else {
                    self.selected_branch
                }),
                GitPanel::Commits if !self.selected_commit.is_empty() => Some(self.selected_commit),
                _ => None,
            };
            if let Some(url) = vmux_git::GitPageUrl::from_view(root, panel, choice).build() {
                views.push(AddressOption {
                    label_key: label.into(),
                    icon: Some(panel.icon()),
                    intent: Some(AddressIntent::Navigate { url }),
                    ..Default::default()
                });
            }
        }
        AddressCrumb {
            entry: AddressOption {
                label_key: panel_label.into(),
                icon: Some(self.focused_panel.icon()),
                intent: vmux_git::GitPageUrl::from_view(root, self.focused_panel, selection)
                    .build()
                    .map(|url| AddressIntent::Navigate { url }),
                ..Default::default()
            },
            options: views,
            ..Default::default()
        }
    }
}

struct CommitAddressCrumb<'a> {
    repository: &'a GitRepositorySnapshot,
    focused_panel: GitPanel,
    selected_commit: &'a str,
    commits_progress: GitCatalogProgress,
}

impl CommitAddressCrumb<'_> {
    fn build(&self) -> Option<AddressCrumb> {
        if self.focused_panel != GitPanel::Commits {
            return None;
        }
        let root = std::path::Path::new(&self.repository.repo_root);
        let mut commits = Vec::new();
        let mut selected = None;
        for commit in &self.repository.commits {
            let entry = AddressOption {
                label: commit.short_sha.clone(),
                title: commit.summary.clone(),
                identity: commit.sha.clone(),
                intent: vmux_git::GitPageUrl::from_view(root, GitPanel::Commits, Some(&commit.sha))
                    .build()
                    .map(|url| AddressIntent::Navigate { url }),
                ..Default::default()
            };
            if commit.sha == self.selected_commit {
                selected = Some(entry.clone());
            }
            commits.push(entry);
        }
        if selected.is_none() && !self.selected_commit.is_empty() {
            let entry = AddressOption {
                label: self.selected_commit.chars().take(7).collect(),
                title: self.selected_commit.to_string(),
                identity: self.selected_commit.to_string(),
                intent: vmux_git::GitPageUrl::from_view(
                    root,
                    GitPanel::Commits,
                    Some(self.selected_commit),
                )
                .build()
                .map(|url| AddressIntent::Navigate { url }),
                ..Default::default()
            };
            commits.insert(0, entry.clone());
            selected = Some(entry);
        }
        let entry = selected?;
        Some(AddressCrumb {
            entry,
            options: commits,
            active: true,
            pending: self.commits_progress.loading,
            on_more: self
                .commits_progress
                .has_more
                .then_some(AddressIntent::GitCatalogNext {
                    catalog: GitCatalog::Commits,
                }),
            ..Default::default()
        })
    }
}

struct HeaderToolbar<'a> {
    repo_root: &'a str,
    focused_panel: GitPanel,
    can_push: bool,
    branch_checkout: Option<GitBranchCheckout>,
    viewed_count: usize,
    viewed_total: u32,
}

impl HeaderToolbar<'_> {
    fn build(self) -> Vec<ToolbarControl> {
        let mut toolbar = Vec::new();
        if self.focused_panel == GitPanel::Branches && self.viewed_total > 0 {
            toolbar.push(ToolbarControl::badge(format!(
                "{} / {} {}",
                self.viewed_count,
                self.viewed_total,
                translate("git-viewed")
            )));
        }
        let root = self.repo_root.to_string();
        if self.focused_panel == GitPanel::Branches
            && let Some(checkout) = self.branch_checkout
        {
            toolbar.push(
                ToolbarControl::button(translate("git-checkout"), move |_| {
                    if checkout.start_point.is_empty() {
                        let _ = send(&ProjectActivateRequest {
                            path: root.clone(),
                            branch: checkout.branch.clone(),
                            checkout: checkout.checkout.clone(),
                            pane_id: None,
                        });
                    } else {
                        let _ = send(&GitCreateBranchRequest {
                            repo_root: root.clone(),
                            branch: checkout.branch.clone(),
                            start_point: checkout.start_point.clone(),
                        });
                    }
                })
                .icon(LineIcon::GitBranch)
                .primary(),
            );
        } else {
            toolbar.push(
                ToolbarControl::button(translate("git-push-label"), move |_| {
                    let _ = send(&GitPushRequest { path: root.clone() });
                })
                .icon(LineIcon::Upload)
                .primary()
                .disabled(!self.can_push),
            );
        }
        toolbar
    }
}

#[component]
pub(super) fn RepositoryStatusBar(
    branch: String,
    changed_files: usize,
    ahead: u32,
    behind: u32,
    focused_panel: GitPanel,
) -> Element {
    let panel_label = translate(match focused_panel {
        GitPanel::Files => "git-changes",
        GitPanel::Branches => "git-branch-changes",
        GitPanel::Commits => "git-commits",
        GitPanel::Stash => "git-stashes",
    });
    let sync_summary = match (ahead, behind) {
        (0, 0) => String::new(),
        (a, 0) => format!("↑{a}"),
        (0, b) => format!("↓{b}"),
        (a, b) => format!("↑{a} ↓{b}"),
    };
    let dot_tone = if changed_files > 0 {
        StatusDotTone::Warning
    } else {
        StatusDotTone::Success
    };
    rsx! {
        StatusBar {
            aria_label: translate("git-status"),
            leading: rsx! {
                if !branch.is_empty() {
                    StatusBarItem {
                        label: branch,
                        icon: Some(LineIcon::GitBranch),
                        tone: Some(dot_tone),
                    }
                }
                if !sync_summary.is_empty() {
                    StatusBarItem {
                        label: sync_summary,
                    }
                }
            },
            trailing: rsx! {
                StatusBarItem {
                    label: translate_with(
                        "common-items",
                        &[("count", TranslationValue::Number(changed_files as i64))],
                    ),
                }
                StatusBarItem {
                    label: panel_label,
                    active: true,
                }
            },
        }
    }
}
