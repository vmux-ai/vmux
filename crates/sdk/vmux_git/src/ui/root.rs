#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_api::address::PageAddressUiState;
use vmux_api::annotation::AnnotationUiState;
use vmux_api::input::{KeyContextRequest, KeyStroke};
use vmux_api::page_location::PageLocationUiState;
use vmux_ui::components::error_boundary::PaneErrorBoundary;
use vmux_ui::dom::DocumentSelection;
use vmux_ui::hooks::{
    ClaimedCommand, KeyClaimed, Unclaimed, send, use_key_claim, use_theme, use_ui_state,
};
use vmux_ui::i18n::translate;

use super::branches::BranchPromptDialog;
use super::callbacks::Callbacks;
use super::dashboard::GitDashboard;
use super::empty::EmptyRepository;
use super::state::PageState;
use crate::state::Panel;

#[component]
pub fn Page(
    #[props(default)] routes: crate::UiRoutes,
    #[props(default)] callbacks: Callbacks,
) -> Element {
    use_context_provider(|| routes);
    use_context_provider(|| callbacks);
    use_theme();
    use_ui_state::<crate::state::RepositoryUiState>();
    use_ui_state::<crate::review::ReviewUiState>();
    use_ui_state::<AnnotationUiState>();
    use_ui_state::<PageLocationUiState>();
    use_ui_state::<PageAddressUiState>();
    let state = PageState::from(());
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
                Panel::Files => "git.files",
                Panel::Branches => "git.branches",
                Panel::Commits => "git.commits",
                Panel::Stash => "git.stash",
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
                let claimed = ClaimedCommand::from((&keys, &event)).0.is_some();
                let _ = KeyClaimed::from((&keys, &event, |stroke: KeyStroke| {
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
                        && bool::from(DocumentSelection)
                    {
                        return true;
                    }
                    (stroke.mods.super_key || stroke.mods.alt) && !claimed
                }));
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
    use crate::state::Panel;

    #[test]
    fn number_keys_select_panels() {
        assert_eq!(Panel::try_from("0"), Ok(Panel::Files));
        assert_eq!(Panel::try_from("1"), Ok(Panel::Files));
        assert_eq!(Panel::try_from("2"), Ok(Panel::Branches));
        assert_eq!(Panel::try_from("3"), Ok(Panel::Commits));
        assert_eq!(Panel::try_from("4"), Ok(Panel::Stash));
        assert_eq!(Panel::try_from("5"), Err(()));
    }

    #[test]
    fn tab_cycles_panels_in_both_directions() {
        assert_eq!(Panel::from((Panel::Commits, false)), Panel::Stash);
        assert_eq!(Panel::from((Panel::Stash, false)), Panel::Files);
        assert_eq!(Panel::from((Panel::Stash, true)), Panel::Commits);
        assert_eq!(Panel::from((Panel::Files, true)), Panel::Stash);
    }
}
