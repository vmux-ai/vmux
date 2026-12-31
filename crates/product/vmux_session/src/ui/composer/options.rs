use crate::event::{
    ChatDismissSelectorRequest, ChatGoToBranch, ChatListChooseRequest, ChatListSelectionChanged,
    ChatSelectWorkspace, ModelOptionEntry, SelectMode, SetAgentEffort, SetLiveViewPolicy,
};
use crate::ui::state::Chat;
use dioxus::prelude::*;
use vmux_api::protocol::AcpModeOption;
use vmux_ui::components::composer::{PROMPT_INPUT_ID, PromptFocus};
use vmux_ui::components::composer_bar::{
    BranchMenuData, ComposerMenuKind, ComposerMenus, EffortMenuData, LiveViewMenuData,
    PermissionMenuData, ProjectMenuData,
};
use vmux_ui::components::model_menu::ModelMenu;
use vmux_ui::components::project_picker::ProjectPick;
use vmux_ui::focus::FocusClaim;
use vmux_ui::hooks::send;

#[component]
pub(super) fn ChatComposerMenus(chat: Chat) -> Element {
    let menus = ChatMenuSet::from(chat);
    let opened = (chat.opened_menu)();
    let navigation_open = matches!(
        opened,
        Some(ComposerMenuKind::Project | ComposerMenuKind::Branch)
    );
    if (chat.in_use)() && !navigation_open {
        return rsx! {};
    }
    rsx! {
        ComposerMenus {
            opened,
            cursor: chat.menu.read().index as usize,
            on_hover: move |index| {
                let _ = send(&ChatListSelectionChanged {
                    index: index as u32,
                });
            },
            on_dismiss: move |()| {
                let _ = send(&ChatDismissSelectorRequest);
            },
            on_selected: move |()| {
                let _ = send(&ChatDismissSelectorRequest);
            },
            effort: Some(menus.effort),
            permission: Some(menus.permission),
            project: Some(menus.project),
            branch: Some(menus.branch),
            live_view: Some(menus.live_view),
        }
    }
}

#[derive(Clone)]
pub(crate) struct ChatMenuSet {
    effort: EffortMenuData,
    permission: PermissionMenuData,
    project: ProjectMenuData,
    branch: BranchMenuData,
    live_view: LiveViewMenuData,
}

impl From<Chat> for ChatMenuSet {
    fn from(chat: Chat) -> Self {
        let context = chat.composer.value.read().clone();
        let effort_state = chat.model.value.read().clone();
        let agent_key = effort_state.agent_key.clone();
        let effort = EffortMenuData {
            levels: effort_state.effort_levels,
            selected: effort_state.effort_current,
            on_select: EventHandler::new(move |level: String| {
                let _ = send(&SetAgentEffort {
                    agent_key: agent_key.clone(),
                    level,
                });
                () = <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into())));
            }),
        };
        let permission_state = chat.mode.read().clone();
        let permission = PermissionMenuData {
            modes: permission_state.modes,
            current_mode_id: permission_state.current_mode_id,
            on_select: EventHandler::new(move |mode: AcpModeOption| {
                let _ = send(&SelectMode { mode_id: mode.id });
                () = <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into())));
            }),
        };
        let on_pick = |pick: ProjectPick| {
            let _ = send(&ChatGoToBranch {
                project: pick.project,
                branch: pick.branch,
                checkout: pick.checkout,
            });
            () = <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into())));
        };
        let project = ProjectMenuData {
            projects: context.projects.clone(),
            loaded: (chat.composer.ready)(),
            on_pick: EventHandler::new(on_pick),
            on_choose_another: EventHandler::new(move |()| {
                let _ = send(&ChatSelectWorkspace);
                () = <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into())));
            }),
        };
        let branches = chat.branches.read().clone();
        let branch = BranchMenuData {
            project: context.cwd.clone(),
            branches: branches.branches,
            loaded: branches.project == context.cwd && !branches.loading,
            on_pick: EventHandler::new(on_pick),
        };

        let live_state = *chat.live_view.read();
        let live_view = LiveViewMenuData {
            terminal: live_state.terminal,
            editor: live_state.editor,
            browser: live_state.browser,
            on_change: EventHandler::new(move |(terminal, editor, browser)| {
                let _ = send(&SetLiveViewPolicy {
                    terminal,
                    editor,
                    browser,
                });
                () = <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into())));
            }),
        };

        Self {
            effort,
            permission,
            project,
            branch,
            live_view,
        }
    }
}

#[component]
pub(super) fn ChatModelMenu(chat: Chat) -> Element {
    rsx! {
        ModelMenu {
            models: chat.selector.read().models.clone(),
            current_model_id: chat.model.value.read().current_model_id.clone(),
            selected: (chat.list_selection)(),
            on_hover: move |index| {
                let _ = send(&ChatListSelectionChanged {
                    index: index as u32,
                });
            },
            on_select: move |(index, _model): (usize, ModelOptionEntry)| {
                let _ = send(&ChatListChooseRequest {
                    index: index as u32,
                });
            },
            on_dismiss: move |()| {
                let _ = send(&ChatDismissSelectorRequest);
            },
        }
    }
}
