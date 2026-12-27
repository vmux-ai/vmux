#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_api::input::KeyContextRequest;
use vmux_ui::components::error_boundary::PaneErrorBoundary;
use vmux_ui::dom::DomSelection;
use vmux_ui::hooks::{Unclaimed, send, use_key_claim, use_theme, use_ui_state};
use vmux_ui::i18n::translate;

use super::branches::BranchPromptDialog;
use super::dashboard::GitDashboard;
use super::empty::EmptyRepository;
use super::state::GitPageState;
use crate::state::GitPanel;

#[component]
pub fn Page(#[props(default)] routes: crate::UiRoutes) -> Element {
    use_context_provider(|| routes);
    use_theme();
    use_ui_state::<crate::state::GitUiState>();
    use_ui_state::<crate::review::GitReviewUiState>();
    use_ui_state::<vmux_api::annotation::AnnotationUiState>();
    use_ui_state::<vmux_api::page_location::PageLocationUiState>();
    use_ui_state::<vmux_api::address::PageAddressUiState>();
    let state = GitPageState::use_state();
    use_context_provider(|| state);
    let snapshot = state.snapshot;
    let controller = state.controller;
    let repository_loaded = use_memo(move || snapshot.read().repository.is_some());
    let branch_prompt_visible = use_memo(move || controller.read().branch_prompt.is_some());
    let focused_panel = use_memo(move || controller.read().focused_panel);
    let keys = use_key_claim(Unclaimed::Forwards, move || {
        if branch_prompt_visible() {
            return Vec::new();
        }
        let mut context = vec!["page == git".to_string()];
        if repository_loaded() {
            let panel = match focused_panel() {
                GitPanel::Files => "git.files",
                GitPanel::Branches => "git.branches",
                GitPanel::Commits => "git.commits",
                GitPanel::Stash => "git.stash",
            };
            context.push(panel.to_string());
        }
        context
    });
    use_drop(move || {
        let _ = send(&KeyContextRequest { keys: Vec::new() });
    });

    rsx! {
        document::Title { {translate("git-title")} }
        div {
            class: "git-page relative flex h-screen min-w-0 flex-col overflow-hidden bg-background text-foreground outline-none",
            tabindex: "-1",
            autofocus: true,
            onkeydown: move |event: KeyboardEvent| {
                let claimed = keys.command(&event).is_some();
                keys.on_keydown(&event, |stroke| {
                    if branch_prompt_visible() {
                        return true;
                    }
                    let navigation = !stroke.mods.alt
                        && !stroke.mods.super_key
                        && !stroke.mods.shift
                        && if stroke.mods.ctrl {
                            matches!(stroke.code.as_str(), "KeyN" | "KeyJ" | "KeyP" | "KeyK")
                        } else {
                            matches!(
                                stroke.code.as_str(),
                                "ArrowDown" | "ArrowUp" | "KeyJ" | "KeyK"
                            )
                        };
                    if stroke.repeat && !navigation {
                        return true;
                    }
                    if stroke.mods.ctrl
                        && !stroke.mods.alt
                        && !stroke.mods.super_key
                        && stroke.code == "KeyC"
                        && DomSelection::in_document()
                    {
                        return true;
                    }
                    (stroke.mods.super_key || stroke.mods.alt) && !claimed
                });
            },
            PaneErrorBoundary {
                title: translate("git-title"),
                class: "flex-1".to_string(),
                if repository_loaded() {
                    GitDashboard {}
                } else {
                    EmptyRepository {}
                }
            }
            if branch_prompt_visible() {
                BranchPromptDialog {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::state::GitPanel;

    #[test]
    fn number_keys_select_panels() {
        assert_eq!(GitPanel::from_key("0"), Some(GitPanel::Files));
        assert_eq!(GitPanel::from_key("1"), Some(GitPanel::Files));
        assert_eq!(GitPanel::from_key("2"), Some(GitPanel::Branches));
        assert_eq!(GitPanel::from_key("3"), Some(GitPanel::Commits));
        assert_eq!(GitPanel::from_key("4"), Some(GitPanel::Stash));
        assert_eq!(GitPanel::from_key("5"), None);
    }

    #[test]
    fn tab_cycles_panels_in_both_directions() {
        assert_eq!(GitPanel::Commits.next(false), GitPanel::Stash);
        assert_eq!(GitPanel::Stash.next(false), GitPanel::Files);
        assert_eq!(GitPanel::Stash.next(true), GitPanel::Commits);
        assert_eq!(GitPanel::Files.next(true), GitPanel::Stash);
    }
}
