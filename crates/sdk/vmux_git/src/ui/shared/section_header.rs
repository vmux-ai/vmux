#![allow(non_snake_case)]

use std::path::Path;

use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonVariant};
use vmux_ui::components::checkbox::{Checkbox, CheckboxTone};
use vmux_ui::components::sheet::SheetHeaderChevron;
use vmux_ui::file_icon::TypeIcon;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};
use vmux_ui::navigation::PageNavigation;
use vmux_ui::scroll::ScrollPreload;

use crate::event::{FileGitState, GitPushRequest};

use super::DiffViewState;
use super::layout_update::DiffFingerprint;

const LIST_PAGE_SIZE: usize = 40;

#[derive(Clone, Copy)]
pub(in crate::ui) struct ListPager(Signal<usize>);

impl ListPager {
    pub(in crate::ui) fn use_state() -> Self {
        Self(use_signal(|| LIST_PAGE_SIZE))
    }

    pub(in crate::ui) fn visible(self, total: usize) -> usize {
        self.0().min(total)
    }

    pub(in crate::ui) fn load_more(self, event: Event<ScrollData>, total: usize) {
        let current = self.0();
        if current >= total {
            return;
        }
        if !ScrollPreload::LIST.reached(&event) {
            return;
        }
        let mut visible = self.0;
        visible.set(current.saturating_add(LIST_PAGE_SIZE).min(total));
    }
}

#[component]
pub fn GitFooter(
    git_state: ReadSignal<FileGitState>,
    leading: Element,
    always_visible: bool,
    children: Element,
) -> Element {
    let state = git_state();
    let has_branch = !state.branch.is_empty();
    if !has_branch && !always_visible {
        return rsx! {};
    }
    let can_push = has_branch && state.ahead > 0;

    rsx! {
        div {
            class: "flex h-7 min-w-0 shrink-0 items-center gap-3 overflow-hidden bg-foreground/[0.035] px-4 font-sans text-xs text-muted-foreground",

            {leading}
            if has_branch {
                span {
                    class: "flex min-w-0 max-w-[35%] shrink items-center gap-1.5 text-term-fg",
                    title: "{state.branch}",
                    LineIconView { icon: LineIcon::GitBranch, class: "h-3.5 w-3.5 shrink-0 opacity-80" }
                    span { class: "truncate", "{state.branch}" }
                }
                if state.ahead > 0 || state.behind > 0 {
                    span { class: "flex shrink-0 items-center gap-2 opacity-70",
                        span { class: "flex items-center gap-0.5",
                            LineIconView { icon: LineIcon::ArrowUp, class: "h-3 w-3" }
                            "{state.ahead}"
                        }
                        span { class: "flex items-center gap-0.5",
                            LineIconView { icon: LineIcon::ArrowDown, class: "h-3 w-3" }
                            "{state.behind}"
                        }
                    }
                }
            }

            div { class: "flex min-w-0 flex-1 items-center gap-3 overflow-hidden",
                if !state.message.is_empty() {
                    span {
                        class: "min-w-0 flex-1 truncate text-destructive",
                        title: "{state.message}",
                        "{state.message}"
                    }
                }
            }

            if can_push {
                Button {
                    variant: ButtonVariant::Ghost,
                    class: "h-auto shrink-0 gap-1 px-2 py-0.5 text-xs hover:bg-foreground/10",
                    onclick: move |_| {
                        let _ = send(&GitPushRequest { path: git_state().path });
                    },
                    LineIconView { icon: LineIcon::Upload, class: "h-3 w-3" }
                    {translate("git-push")}
                }
            }
            {children}
        }
    }
}

impl DiffViewState {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn toggle_viewed(
        &self,
        key: String,
        fingerprint: Option<DiffFingerprint>,
        checked: bool,
        height_element: &str,
        identity: &str,
        reveal_path: &str,
        onviewedchange: Option<EventHandler<usize>>,
    ) {
        vmux_ui::animation::Height::transition(height_element);
        let mut viewed_files = self.viewed_files;
        let mut collapsed_files = self.collapsed_files;
        let mut viewed = viewed_files.write();
        let mut collapsed = collapsed_files.write();
        viewed.toggle(key, fingerprint, checked, &mut collapsed);
        if let Some(handler) = onviewedchange {
            handler.call(viewed.count(identity, self.layout_cache.borrow().layout.file_paths()));
        }
        self.layout_cache.borrow().layout.reveal(
            identity,
            &collapsed,
            reveal_path,
            self.render_window,
        );
    }

    pub(super) fn toggle_collapsed(
        &self,
        key: &str,
        height_element: &str,
        identity: &str,
        reveal_path: &str,
    ) {
        vmux_ui::animation::Height::transition(height_element);
        let mut collapsed_files = self.collapsed_files;
        let mut files = collapsed_files.write();
        if !files.remove(key) {
            files.insert(key.to_string());
        }
        self.layout_cache
            .borrow()
            .layout
            .reveal(identity, &files, reveal_path, self.render_window);
    }
}

#[component]
pub(super) fn DiffSectionHeader(
    file_path: String,
    repo_root: ReadSignal<String>,
    placeholder: bool,
    collapsed: bool,
    viewed: bool,
    on_viewed_change: EventHandler<bool>,
    on_toggle_collapse: EventHandler<()>,
) -> Element {
    let file_url =
        vmux_path::FileUrl::from_path(&Path::new(&repo_root()).join(&file_path), None, None, None);
    rsx! {
        div {
            id: crate::GitUrl::file_hash(file_path.as_bytes()),
            class: "sticky left-0 top-0 z-10 flex h-9 w-full min-w-0 scroll-mt-2 items-center gap-2 rounded-t-lg bg-inherit px-3 font-sans text-[11px] font-semibold text-foreground backdrop-blur-xl",
            TypeIcon { path: file_path.clone(), is_dir: false, class: "size-3.5 shrink-0" }
            button {
                r#type: "button",
                class: "min-w-0 flex-1 truncate text-left font-mono transition-colors hover:text-primary hover:underline",
                title: file_path.clone(),
                onclick: move |_| { PageNavigation::stack(file_url.clone()); },
                "{file_path}"
            }
            if !placeholder {
                label { class: "flex shrink-0 cursor-pointer items-center gap-1.5 font-sans font-normal text-muted-foreground",
                    Checkbox {
                        checked: viewed,
                        tone: CheckboxTone::Neutral,
                        class: "border-foreground/25",
                        aria_label: translate("git-viewed"),
                        on_checked_change: move |checked| on_viewed_change.call(checked),
                    }
                    {translate("git-viewed")}
                }
                SheetHeaderChevron {
                    expanded: !collapsed,
                    label: translate(if collapsed { "common-expand" } else { "common-collapse" }),
                    onclick: move |_| on_toggle_collapse.call(()),
                }
            }
        }
    }
}
