#![allow(non_snake_case)]

use std::path::Path;

use dioxus::prelude::*;
use vmux_api::BuiltinIcon;
use vmux_api::address::{AddressCrumb, AddressIntent, AddressOption, PageAddress};
use vmux_ecs::event::space::ProjectActivateRequest;
use vmux_ui::components::page_address::{PageBreadcrumbs, PageToolbar, ToolbarControl};
use vmux_ui::components::status_bar::{StatusBar, StatusBarItem, StatusDotTone};
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::LineIcon;

use crate::event::*;
use crate::state::{GitBranchCheckout, GitBranchCollection, GitCatalogProgress, GitPanel};
use crate::{BuiltRoute, UiRoutes};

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
    let routes = try_use_context::<UiRoutes>().unwrap_or_default();
    let address = PageAddress::from(&HeaderAddress {
        repository: &repository,
        focused_panel,
        selected_branch: &selected_branch,
        selected_commit: &selected_commit,
        commits_progress,
        routes,
    });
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
    routes: UiRoutes,
}

impl From<&HeaderAddress<'_>> for AddressCrumb {
    fn from(header: &HeaderAddress<'_>) -> Self {
        let root = Path::new(&header.repository.repo_root);
        let panel_label = match header.focused_panel {
            GitPanel::Files => "git-changes",
            GitPanel::Branches => "git-branch-changes",
            GitPanel::Commits => "git-commits",
            GitPanel::Stash => "git-stashes",
        };
        let selection = match header.focused_panel {
            GitPanel::Branches => Some(header.selected_branch),
            GitPanel::Commits => Some(header.selected_commit),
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
                GitPanel::Branches => Some(if header.selected_branch.is_empty() {
                    header.repository.branch.as_str()
                } else {
                    header.selected_branch
                }),
                GitPanel::Commits if !header.selected_commit.is_empty() => {
                    Some(header.selected_commit)
                }
                _ => None,
            };
            if let Some(url) = BuiltRoute::from((header.routes, root, panel, choice)).0 {
                views.push(AddressOption {
                    label_key: label.into(),
                    icon: Some(panel.icon()),
                    intent: Some(AddressIntent::Navigate { url }),
                    ..Default::default()
                });
            }
        }
        Self {
            entry: AddressOption {
                label_key: panel_label.into(),
                icon: Some(header.focused_panel.icon()),
                intent: BuiltRoute::from((header.routes, root, header.focused_panel, selection))
                    .0
                    .map(|url| AddressIntent::Navigate { url }),
                ..Default::default()
            },
            options: views,
            ..Default::default()
        }
    }
}

impl From<&HeaderAddress<'_>> for PageAddress {
    fn from(header: &HeaderAddress<'_>) -> Self {
        let root = Path::new(&header.repository.repo_root);
        let git_url = BuiltRoute::from((header.routes, root))
            .0
            .unwrap_or_else(|| header.routes.root_url.to_string());
        let current_page = AddressOption {
            label_key: "git-title".into(),
            icon: Some(BuiltinIcon::GitBranch),
            intent: Some(AddressIntent::Navigate { url: git_url }),
            ..Default::default()
        };
        let mut address = Self {
            current: current_page.clone(),
            contextual: vec![
                current_page,
                AddressOption {
                    label_key: "editor-editor".into(),
                    icon: Some(BuiltinIcon::Code),
                    intent: Some(AddressIntent::Navigate {
                        url: "file://".to_string(),
                    }),
                    ..Default::default()
                },
            ],
            fixed: vec![AddressCrumb::from(header)],
            ..Default::default()
        };
        if header.focused_panel != GitPanel::Commits {
            return address;
        }
        let mut commits = Vec::new();
        let mut selected = None;
        for commit in &header.repository.commits {
            let entry = AddressOption {
                label: commit.short_sha.clone(),
                title: commit.summary.clone(),
                identity: commit.sha.clone(),
                intent: BuiltRoute::from((
                    header.routes,
                    root,
                    GitPanel::Commits,
                    Some(commit.sha.as_str()),
                ))
                .0
                .map(|url| AddressIntent::Navigate { url }),
                ..Default::default()
            };
            if commit.sha == header.selected_commit {
                selected = Some(entry.clone());
            }
            commits.push(entry);
        }
        if selected.is_none() && !header.selected_commit.is_empty() {
            let entry = AddressOption {
                label: header.selected_commit.chars().take(7).collect(),
                title: header.selected_commit.to_string(),
                identity: header.selected_commit.to_string(),
                intent: BuiltRoute::from((
                    header.routes,
                    root,
                    GitPanel::Commits,
                    Some(header.selected_commit),
                ))
                .0
                .map(|url| AddressIntent::Navigate { url }),
                ..Default::default()
            };
            commits.insert(0, entry.clone());
            selected = Some(entry);
        }
        if let Some(entry) = selected {
            address.fixed.push(AddressCrumb {
                entry,
                options: commits,
                active: true,
                pending: header.commits_progress.loading,
                on_more: header.commits_progress.has_more.then_some(
                    AddressIntent::GitCatalogNext {
                        catalog: GitCatalog::Commits,
                    },
                ),
                ..Default::default()
            });
        }
        address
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
