#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_tui_dom::prelude::*;
use vmux_tui_dom::theme::ThemeStore;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use crate::event::{
    FileStatus, GitBranchCollectionSelectRequest, GitBranchFileSelectRequest,
    GitBranchSelectRequest, GitCatalog, GitCatalogNextRequest, GitCommitSelectRequest,
    GitFileSelectRequest, GitPathChange, GitStashSelectRequest,
};
use crate::state::GitBranchCollection;
use crate::ui::state::GitPageState;

#[component]
pub(super) fn ChangesPanel() -> Element {
    let state = use_context::<GitPageState>();
    let snap = state.snapshot.read();
    let controller = state.controller.read();
    let files = snap
        .repository
        .as_ref()
        .map(|repo| repo.files.clone())
        .unwrap_or_default();
    let selected = controller.selected_path_bytes.clone();
    let mut scroll = use_signal(|| 0usize);

    if files.is_empty() {
        return rsx! {
            View {
                padding: EdgeInsets::all(1),
                Text {
                    text: translate("git-status-clean"),
                    fg: Color::Ansi(8),
                }
            }
        };
    }

    let total = files.len();
    let offset = scroll().min(total.saturating_sub(1));
    rsx! {
        VirtualList {
            total,
            viewport_rows: 24,
            scroll_offset: offset,
            on_wheel: move |wheel: ScrollWheelEvent| {
                let current = (*scroll.peek()).min(total.saturating_sub(1));
                if wheel.delta_y > 0 {
                    scroll.set((current + 2).min(total.saturating_sub(1)));
                } else {
                    scroll.set(current.saturating_sub(2));
                }
            },
            render_item: Callback::new(move |idx: usize| {
                let entry = files[idx].clone();
                let is_selected = entry.path_bytes == selected;
                let (badge, fg) = match entry.status {
                    FileStatus::Staged => ("S", Color::Rgb(120, 215, 135)),
                    FileStatus::StagedModified => ("SM", Color::Rgb(120, 215, 135)),
                    FileStatus::Modified if entry.staged => ("M", Color::Rgb(120, 215, 135)),
                    FileStatus::Modified => ("M", Color::Rgb(235, 195, 110)),
                    FileStatus::Untracked => ("U", Color::Rgb(235, 195, 110)),
                    FileStatus::Deleted => ("D", Color::Rgb(235, 110, 110)),
                    FileStatus::Conflicted => ("!", Color::Rgb(245, 90, 90)),
                    FileStatus::Clean => ("·", Color::Ansi(8)),
                };
                let path = entry.path.clone();
                let click_bytes = entry.path_bytes.clone();
                let preset = ThemeStore::load();
                let p = preset.palette();
                let sel_bg = Color::from(p.surface);
                let sel_fg = Color::from(p.fg);
                rsx! {
                    View {
                        direction: FlexDirection::Row,
                        column_gap: 1,
                        bg: if is_selected { sel_bg } else { Color::Reset },
                        on_mouse: move |mouse: TuiMouseEvent| {
                            if matches!(mouse.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                                let _ = send(&GitFileSelectRequest {
                                    path_bytes: click_bytes.clone(),
                                });
                            }
                        },
                        Text { text: badge.to_string(), fg, bold: true }
                        Text {
                            text: path,
                            fg: if is_selected { sel_fg } else { Color::Reset },
                            bold: is_selected,
                            flex_grow: 1.0,
                        }
                    }
                }
            }),
        }
    }
}

#[component]
pub(super) fn BranchesPanel() -> Element {
    let state = use_context::<GitPageState>();
    let snap = state.snapshot.read();
    let controller = state.controller.read();
    let active_collection = controller.branch_collection;
    let selected_branch = controller.selected_branch.clone();
    let selected_file = controller.selected_branch_path_bytes.clone();
    let repo = snap.repository.as_ref();
    let branch_files = snap.branch_files.clone();
    let items: Vec<(String, String, bool)> = match active_collection {
        GitBranchCollection::Local => repo
            .map(|repo| {
                repo.branches
                    .iter()
                    .map(|branch| {
                        (
                            branch.name.clone(),
                            branch.short_sha.clone(),
                            branch.current,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default(),
        GitBranchCollection::Remote => repo
            .map(|repo| {
                repo.remote_branches
                    .iter()
                    .map(|branch| (branch.name.clone(), branch.short_sha.clone(), false))
                    .collect()
            })
            .unwrap_or_default(),
        GitBranchCollection::Tags => repo
            .map(|repo| {
                repo.tags
                    .iter()
                    .map(|tag| (tag.name.clone(), tag.short_sha.clone(), false))
                    .collect()
            })
            .unwrap_or_default(),
    };
    let has_more = snap.catalog(active_collection.into()).has_more;
    let catalog: GitCatalog = active_collection.into();
    let mut scroll = use_signal(|| (GitBranchCollection::Local, 0usize));
    let total = items.len();
    let (saved_col, saved_offset) = scroll();
    let offset = if saved_col == active_collection {
        saved_offset.min(total.saturating_sub(1))
    } else {
        0
    };

    rsx! {
        View {
            direction: FlexDirection::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            View {
                direction: FlexDirection::Row,
                column_gap: 1,
                CollectionTab { collection: GitBranchCollection::Local, label: "Local".to_string(), active: active_collection }
                CollectionTab { collection: GitBranchCollection::Remote, label: "Remote".to_string(), active: active_collection }
                CollectionTab { collection: GitBranchCollection::Tags, label: "Tags".to_string(), active: active_collection }
            }
            Rule { fg: Color::Ansi(8) }
            VirtualList {
                total,
                viewport_rows: 12,
                scroll_offset: offset,
                on_wheel: move |wheel: ScrollWheelEvent| {
                    let (saved_col, saved_offset) = *scroll.peek();
                    let current = if saved_col == active_collection {
                        saved_offset.min(total.saturating_sub(1))
                    } else {
                        0
                    };
                    if wheel.delta_y > 0 {
                        let next = (current + 2).min(total.saturating_sub(1));
                        scroll.set((active_collection, next));
                        if has_more && next + 4 >= total {
                            let _ = send(&GitCatalogNextRequest { catalog });
                        }
                    } else {
                        scroll.set((active_collection, current.saturating_sub(2)));
                    }
                },
                render_item: Callback::new(move |idx: usize| {
                    let (name, sha, current) = items[idx].clone();
                    let is_selected = name == selected_branch;
                    let click_name = name.clone();
                    let prefix = if current { "* " } else { "  " };
                    let p = ThemeStore::load().palette();
                    let sel_bg = Color::from(p.surface);
                    let sel_fg = Color::from(p.fg);
                    let cur_fg = Color::from(p.green);
                    rsx! {
                        View {
                            direction: FlexDirection::Row,
                            column_gap: 1,
                            bg: if is_selected { sel_bg } else { Color::Reset },
                            on_mouse: move |mouse: TuiMouseEvent| {
                                if matches!(mouse.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                                    let _ = send(&GitBranchSelectRequest {
                                        reference: click_name.clone(),
                                    });
                                }
                            },
                            Text {
                                text: format!("{prefix}{name}"),
                                fg: if current { cur_fg } else if is_selected { sel_fg } else { Color::Reset },
                                bold: current || is_selected,
                                flex_grow: 1.0,
                            }
                            Text { text: sha, fg: Color::from(p.muted) }
                        }
                    }
                }),
            }
            if !branch_files.is_empty() {
                Rule { fg: Color::Ansi(8) }
                ScrollView {
                    flex_grow: 1.0,
                    for file in branch_files {
                        BranchFileRow {
                            path: file.path.clone(),
                            path_bytes: file.path_bytes.clone(),
                            change: file.change,
                            selected: file.path_bytes == selected_file,
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn CollectionTab(
    collection: GitBranchCollection,
    label: String,
    active: GitBranchCollection,
) -> Element {
    let selected = collection == active;
    rsx! {
        View {
            on_mouse: move |mouse: TuiMouseEvent| {
                if matches!(mouse.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                    let _ = send(&GitBranchCollectionSelectRequest { collection });
                }
            },
            Text {
                text: label,
                fg: if selected { Color::Rgb(110, 180, 255) } else { Color::Ansi(8) },
                bold: selected,
                underline: selected,
            }
        }
    }
}

#[component]
fn BranchFileRow(
    path: String,
    path_bytes: Vec<u8>,
    change: GitPathChange,
    selected: bool,
) -> Element {
    let (code, fg) = match change {
        GitPathChange::Added | GitPathChange::Copied => ("A", Color::Rgb(120, 210, 130)),
        GitPathChange::Deleted | GitPathChange::Unmerged => ("D", Color::Rgb(235, 110, 110)),
        GitPathChange::Modified | GitPathChange::Renamed | GitPathChange::TypeChanged => {
            ("M", Color::Rgb(235, 195, 110))
        }
    };
    let click_bytes = path_bytes.clone();
    let p = ThemeStore::load().palette();
    let sel_bg = Color::from(p.surface);
    let sel_fg = Color::from(p.fg);
    rsx! {
        View {
            direction: FlexDirection::Row,
            column_gap: 1,
            bg: if selected { sel_bg } else { Color::Reset },
            on_mouse: move |mouse: TuiMouseEvent| {
                if matches!(mouse.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                    let _ = send(&GitBranchFileSelectRequest {
                        path_bytes: click_bytes.clone(),
                    });
                }
            },
            Text { text: code.to_string(), fg, bold: true }
            Text {
                text: path,
                fg: if selected { sel_fg } else { Color::Reset },
                bold: selected,
                flex_grow: 1.0,
            }
        }
    }
}

#[component]
pub(super) fn CommitsPanel() -> Element {
    let state = use_context::<GitPageState>();
    let snap = state.snapshot.read();
    let selected = state.controller.read().selected_commit.clone();
    let commits = snap
        .repository
        .as_ref()
        .map(|repo| repo.commits.clone())
        .unwrap_or_default();
    let has_more = snap.commits.has_more;
    let mut scroll = use_signal(|| 0usize);
    let total = commits.len();
    let offset = scroll().min(total.saturating_sub(1));

    rsx! {
        VirtualList {
            total,
            viewport_rows: 24,
            scroll_offset: offset,
            on_wheel: move |wheel: ScrollWheelEvent| {
                let current = (*scroll.peek()).min(total.saturating_sub(1));
                if wheel.delta_y > 0 {
                    let next = (current + 2).min(total.saturating_sub(1));
                    scroll.set(next);
                    if has_more && next + 6 >= total {
                        let _ = send(&GitCatalogNextRequest {
                            catalog: GitCatalog::Commits,
                        });
                    }
                } else {
                    scroll.set(current.saturating_sub(2));
                }
            },
            render_item: Callback::new(move |idx: usize| {
                let commit = commits[idx].clone();
                let is_selected = commit.sha == selected;
                let click_sha = commit.sha.clone();
                let p = ThemeStore::load().palette();
                let sel_bg = Color::from(p.surface);
                let sel_fg = Color::from(p.fg);
                rsx! {
                    View {
                        direction: FlexDirection::Row,
                        column_gap: 1,
                        bg: if is_selected { sel_bg } else { Color::Reset },
                        on_mouse: move |mouse: TuiMouseEvent| {
                            if matches!(mouse.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                                let _ = send(&GitCommitSelectRequest {
                                    commit: click_sha.clone(),
                                });
                            }
                        },
                        Text { text: commit.short_sha, fg: Color::from(p.gold) }
                        Text {
                            text: commit.summary,
                            fg: if is_selected { sel_fg } else { Color::Reset },
                            bold: is_selected,
                            flex_grow: 1.0,
                        }
                    }
                }
            }),
        }
    }
}

#[component]
pub(super) fn StashPanel() -> Element {
    let state = use_context::<GitPageState>();
    let snap = state.snapshot.read();
    let selected = state.controller.read().selected_stash.clone();
    let stashes = snap
        .repository
        .as_ref()
        .map(|repo| repo.stashes.clone())
        .unwrap_or_default();
    let mut scroll = use_signal(|| 0usize);
    let total = stashes.len();

    if stashes.is_empty() {
        return rsx! {
            View {
                padding: EdgeInsets::all(1),
                Text { text: translate("git-stashes"), fg: Color::Ansi(8), dim: true }
            }
        };
    }

    let offset = scroll().min(total.saturating_sub(1));

    rsx! {
        VirtualList {
            total,
            viewport_rows: 24,
            scroll_offset: offset,
            on_wheel: move |wheel: ScrollWheelEvent| {
                let current = (*scroll.peek()).min(total.saturating_sub(1));
                if wheel.delta_y > 0 {
                    scroll.set((current + 2).min(total.saturating_sub(1)));
                } else {
                    scroll.set(current.saturating_sub(2));
                }
            },
            render_item: Callback::new(move |idx: usize| {
                let stash = stashes[idx].clone();
                let is_selected = stash.reference == selected;
                let click_ref = stash.reference.clone();
                let p = ThemeStore::load().palette();
                let sel_bg = Color::from(p.surface);
                let sel_fg = Color::from(p.fg);
                rsx! {
                    View {
                        direction: FlexDirection::Row,
                        column_gap: 1,
                        bg: if is_selected { sel_bg } else { Color::Reset },
                        on_mouse: move |mouse: TuiMouseEvent| {
                            if matches!(mouse.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                                let _ = send(&GitStashSelectRequest {
                                    reference: click_ref.clone(),
                                });
                            }
                        },
                        Text { text: stash.reference, fg: Color::from(p.accent) }
                        Text {
                            text: stash.message,
                            fg: if is_selected { sel_fg } else { Color::Reset },
                            bold: is_selected,
                            flex_grow: 1.0,
                        }
                    }
                }
            }),
        }
    }
}
