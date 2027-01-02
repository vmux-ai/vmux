#![allow(non_snake_case)]

use std::path::Path;

use dioxus::prelude::*;
use vmux_api::BuiltinIcon;
use vmux_api::address::{AddressCrumb, AddressIntent, AddressOption, PageAddress};
use vmux_api::space::ProjectActivateRequest;
use vmux_ui::components::page_address::{PageBreadcrumbs, PageToolbar, ToolbarControl};
use vmux_ui::components::status_bar::{StatusBar, StatusBarItem, StatusDotTone};
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::LineIcon;

use super::callbacks::Callbacks;
use crate::event::{GitCatalog, RepositorySnapshot};
use crate::state::{BranchCheckout, BranchCollection, CatalogProgress, Panel};
use crate::{BuiltRoute, UiRoutes};

#[component]
pub(super) fn RepositoryHeader(
    repository: RepositorySnapshot,
    focused_panel: Panel,
    selected_branch: String,
    selected_commit: String,
    can_push: bool,
    branch_checkout: Option<BranchCheckout>,
    commits_progress: CatalogProgress,
    viewed_count: usize,
    viewed_total: u32,
) -> Element {
    let callbacks = try_use_context::<Callbacks>().unwrap_or_default();
    let routes = try_use_context::<UiRoutes>().unwrap_or_default();
    let address = PageAddress::from(&HeaderAddress {
        repository: &repository,
        focused_panel,
        selected_branch: &selected_branch,
        selected_commit: &selected_commit,
        commits_progress,
        routes,
    });
    let mut toolbar = Vec::new();
    if focused_panel == Panel::Branches && viewed_total > 0 {
        toolbar.push(ToolbarControl::from(format!(
            "{viewed_count} / {viewed_total} {}",
            translate("git-viewed")
        )));
    }
    let toolbar_root = repository.repo_root.clone();
    if focused_panel == Panel::Branches
        && let Some(checkout) = branch_checkout
    {
        toolbar.push(ToolbarControl {
            icon: Some(LineIcon::GitBranch),
            primary: true,
            ..ToolbarControl::from((translate("git-checkout"), move |_| {
                if checkout.start_point.is_empty() {
                    let _ = send(&ProjectActivateRequest {
                        path: toolbar_root.clone(),
                        branch: checkout.branch.clone(),
                        checkout: checkout.checkout.clone(),
                        pane_id: None,
                    });
                } else {
                    callbacks.on_create_branch.call((
                        toolbar_root.clone(),
                        checkout.branch.clone(),
                        checkout.start_point.clone(),
                    ));
                }
            }))
        });
    } else {
        toolbar.push(ToolbarControl {
            icon: Some(LineIcon::Upload),
            primary: true,
            disabled: !can_push,
            ..ToolbarControl::from((translate("git-push-label"), move |_| {
                callbacks.on_push.call(toolbar_root.clone());
            }))
        });
    }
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
                    callbacks.on_branch_select.call(reference);
                }
                AddressIntent::GitCommit { commit } => {
                    callbacks.on_commit_select.call(commit);
                }
                AddressIntent::GitCatalogNext { catalog } => {
                    callbacks.on_catalog_next.call(catalog);
                }
                AddressIntent::Section { id } => match id.as_str() {
                    "changes" => {
                        callbacks.on_panel_select.call(Panel::Files);
                    }
                    "branches" => {
                        callbacks.on_branch_diff_select.call(());
                    }
                    "commits" if !first_commit.is_empty() => {
                        callbacks.on_commit_select.call(first_commit.clone());
                    }
                    "commits" => {
                        callbacks.on_panel_select.call(Panel::Commits);
                    }
                    "stash" => {
                        callbacks.on_panel_select.call(Panel::Stash);
                    }
                    "browse-project" => {
                        callbacks.on_repository_picker.call(picker_root.clone());
                    }
                    "local" | "remote" | "tags" => {
                        let collection = match id.as_str() {
                            "remote" => BranchCollection::Remote,
                            "tags" => BranchCollection::Tags,
                            _ => BranchCollection::Local,
                        };
                        callbacks.on_branch_collection_select.call(collection);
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
    repository: &'a RepositorySnapshot,
    focused_panel: Panel,
    selected_branch: &'a str,
    selected_commit: &'a str,
    commits_progress: CatalogProgress,
    routes: UiRoutes,
}

impl From<&HeaderAddress<'_>> for AddressCrumb {
    fn from(header: &HeaderAddress<'_>) -> Self {
        let root = Path::new(&header.repository.repo_root);
        let panel_label = match header.focused_panel {
            Panel::Files => "git-changes",
            Panel::Branches => "git-branch-changes",
            Panel::Commits => "git-commits",
            Panel::Stash => "git-stashes",
        };
        let selection = match header.focused_panel {
            Panel::Branches => Some(header.selected_branch),
            Panel::Commits => Some(header.selected_commit),
            Panel::Stash | Panel::Files => None,
        };
        let mut views = Vec::new();
        for (panel, label) in [
            (Panel::Files, "git-changes"),
            (Panel::Branches, "git-branch-changes"),
            (Panel::Commits, "git-commits"),
            (Panel::Stash, "git-stashes"),
        ] {
            let choice = match panel {
                Panel::Branches => Some(if header.selected_branch.is_empty() {
                    header.repository.branch.as_str()
                } else {
                    header.selected_branch
                }),
                Panel::Commits if !header.selected_commit.is_empty() => {
                    Some(header.selected_commit)
                }
                _ => None,
            };
            if let Some(url) = BuiltRoute::from((header.routes, root, panel, choice)).0 {
                views.push(AddressOption {
                    label_key: label.into(),
                    icon: Some(BuiltinIcon::from(panel)),
                    intent: Some(AddressIntent::Navigate { url }),
                    ..Default::default()
                });
            }
        }
        Self {
            entry: AddressOption {
                label_key: panel_label.into(),
                icon: Some(BuiltinIcon::from(header.focused_panel)),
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
        if header.focused_panel != Panel::Commits {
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
                    Panel::Commits,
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
                    Panel::Commits,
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

#[component]
pub(super) fn RepositoryStatusBar(
    branch: String,
    changed_files: usize,
    ahead: u32,
    behind: u32,
    focused_panel: Panel,
) -> Element {
    let panel_label = translate(match focused_panel {
        Panel::Files => "git-changes",
        Panel::Branches => "git-branch-changes",
        Panel::Commits => "git-commits",
        Panel::Stash => "git-stashes",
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
