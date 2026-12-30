use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_manifest::command::{CommandBindingPlugin, CommandDispatch};
use vmux_ui::prompt_recall::PromptHistoryDirection;

use super::super::composer::{ComposerDismissSelector, ComposerRecallHistory, ComposerState};
use super::super::session::{ChatSnapshotProjection, ChatTranscriptProjection, SessionView};
use super::types::{
    ActiveComposerMenu, ChatHistoryNewerBinding, ChatHistoryOlderBinding, ChatListNextBinding,
    ChatListPreviousBinding, ChatListSelection, ChatLists,
};
use crate::event::{
    ChatBranchesRequest, ChatComposerMenuKind, ChatComposerMenuRequest, ChatComposerMenuState,
    ChatGoToBranch, ChatItem, ChatListKind, ChatListSelectionChanged, ChatListSelectionState,
    ChatSelectWorkspace, SelectMode, SetAgentEffort,
};

pub(super) struct NavigationPlugin;

impl Plugin for NavigationPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CommandBindingPlugin {
            registrations: &[
                ChatListNextBinding::COMMAND_BINDING,
                ChatListPreviousBinding::COMMAND_BINDING,
                ChatHistoryOlderBinding::COMMAND_BINDING,
                ChatHistoryNewerBinding::COMMAND_BINDING,
            ],
        })
        .add_observer(move_list)
        .add_observer(select_list)
        .add_observer(composer_menu)
        .add_observer(move_history);
    }
}

impl ChatLists<'_, '_> {
    pub(super) fn choose_composer_menu(
        &self,
        caller: Entity,
        selected: usize,
        commands: &mut Commands,
    ) -> bool {
        let Ok(ActiveComposerMenu {
            menu: Some(kind), ..
        }) = self.menus.get(caller)
        else {
            return false;
        };
        match kind {
            ChatComposerMenuKind::Effort => {
                let Ok(model) = self.models.get(caller) else {
                    return false;
                };
                let level = match selected.checked_sub(1) {
                    None => String::new(),
                    Some(idx) => match model.0.effort_levels.get(idx) {
                        Some(level) => level.clone(),
                        None => return false,
                    },
                };
                let payload = SetAgentEffort {
                    agent_key: model.0.agent_key.clone(),
                    level,
                };
                commands.trigger(vmux_ecs::UiEvent {
                    page: caller,
                    payload,
                });
            }
            ChatComposerMenuKind::Permission => {
                let Some(mode) = self
                    .modes
                    .get(caller)
                    .ok()
                    .and_then(|modes| modes.0.modes.get(selected))
                else {
                    return false;
                };
                let payload = SelectMode {
                    mode_id: mode.id.clone(),
                };
                commands.trigger(vmux_ecs::UiEvent {
                    page: caller,
                    payload,
                });
            }
            ChatComposerMenuKind::Project => {
                let Ok(context) = self.contexts.get(caller) else {
                    return false;
                };
                let mut roots = context.0.projects.iter().filter(|p| p.depth == 0);
                if let Some(project) = roots.nth(selected) {
                    let payload = ChatGoToBranch {
                        project: project.path.clone(),
                        branch: String::new(),
                        checkout: String::new(),
                    };
                    commands.trigger(vmux_ecs::UiEvent {
                        page: caller,
                        payload,
                    });
                } else if selected == context.0.projects.iter().filter(|p| p.depth == 0).count() {
                    commands.trigger(vmux_ecs::UiEvent {
                        page: caller,
                        payload: ChatSelectWorkspace,
                    });
                } else {
                    return false;
                }
            }
            ChatComposerMenuKind::Branch => {
                let Ok(branches) = self.branches.get(caller) else {
                    return false;
                };
                let Some(branch) = branches.0.branches.get(selected) else {
                    return false;
                };
                let payload = ChatGoToBranch {
                    project: branches.0.project.clone(),
                    branch: branch.branch.clone(),
                    checkout: branch.checkout.clone(),
                };
                commands.trigger(vmux_ecs::UiEvent {
                    page: caller,
                    payload,
                });
            }
            ChatComposerMenuKind::LiveView => {
                return self.choose_live_view(caller, selected, commands);
            }
        }
        true
    }
}

fn move_list(
    trigger: On<CommandDispatch>,
    next: Query<(), With<ChatListNextBinding>>,
    previous: Query<(), With<ChatListPreviousBinding>>,
    lists: ChatLists,
    composers: Query<&ComposerState>,
    mut selections: Query<&mut ChatListSelection>,
    mut commands: Commands,
) {
    let command = trigger.event().command;
    let next = if next.contains(command) {
        true
    } else if previous.contains(command) {
        false
    } else {
        return;
    };
    let caller = trigger.event().invocation.caller;
    let Ok(composer) = composers.get(caller) else {
        return;
    };
    let Some(list) = lists.active(caller, &composer.draft) else {
        return;
    };
    let Ok(mut selection) = selections.get_mut(caller) else {
        return;
    };
    let kind = list.kind;
    let len = list.len;
    if selection.kind != Some(list.kind)
        || selection.composer_menu != list.composer_menu
        || selection.identity != list.identity
    {
        selection.kind = Some(list.kind);
        selection.composer_menu = list.composer_menu;
        selection.identity.clone_from(&list.identity);
        selection.index = list.initial;
    }
    selection.index = selection.index.min(len.saturating_sub(1));
    if len == 0 {
        selection.index = 0;
    } else if next {
        selection.index = (selection.index + 1) % len;
    } else {
        selection.index = (selection.index + len - 1) % len;
    }
    commands.trigger(
        vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
            caller,
            &ChatListSelectionState {
                kind,
                index: selection.index as u32,
            },
        ),
    );
    if let Ok(menu) = ActiveComposerMenu::try_from((&list, selection.index)) {
        commands.entity(caller).insert(menu);
        commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
                caller,
                &ChatComposerMenuState {
                    menu: menu.menu,
                    index: menu.index as u32,
                },
            ),
        );
    }
}

fn select_list(
    trigger: On<vmux_ecs::UiEvent<ChatListSelectionChanged>>,
    lists: ChatLists,
    composers: Query<&ComposerState>,
    mut selections: Query<&mut ChatListSelection>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(composer) = composers.get(webview) else {
        return;
    };
    let Some(list) = lists.active(webview, &composer.draft) else {
        return;
    };
    let Ok(mut selection) = selections.get_mut(webview) else {
        return;
    };
    selection.kind = Some(list.kind);
    selection.composer_menu = list.composer_menu;
    selection.identity.clone_from(&list.identity);
    selection.index = (trigger.event().payload.index as usize).min(list.len.saturating_sub(1));
    commands.trigger(
        vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
            webview,
            &ChatListSelectionState {
                kind: list.kind,
                index: selection.index as u32,
            },
        ),
    );
    if let Ok(menu) = ActiveComposerMenu::try_from((&list, selection.index)) {
        commands.entity(webview).insert(menu);
        commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
                webview,
                &ChatComposerMenuState {
                    menu: menu.menu,
                    index: menu.index as u32,
                },
            ),
        );
    }
}

fn composer_menu(
    trigger: On<vmux_ecs::UiEvent<ChatComposerMenuRequest>>,
    mut menus: Query<&mut ActiveComposerMenu>,
    mut selections: Query<&mut ChatListSelection>,
    views: Query<(), With<SessionView>>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(mut menu) = menus.get_mut(webview) else {
        return;
    };
    let requested = trigger.event().payload.menu;
    menu.menu = match requested {
        Some(requested) if menu.menu == Some(requested) => None,
        requested => requested,
    };
    menu.index = trigger.event().payload.index as usize;
    if let Ok(mut selection) = selections.get_mut(webview) {
        match menu.menu {
            Some(kind) => {
                selection.kind = Some(ChatListKind::Composer);
                selection.composer_menu = Some(kind);
                selection.identity.clear();
                selection.index = menu.index;
            }
            None if selection.kind == Some(ChatListKind::Composer) => {
                selection.kind = None;
                selection.composer_menu = None;
                selection.identity.clear();
                selection.index = 0;
            }
            None => {}
        }
    }
    if menu.menu.is_some() && views.contains(webview) {
        commands.trigger(ComposerDismissSelector { target: webview });
    }
    commands.trigger(
        vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
            webview,
            &ChatComposerMenuState {
                menu: menu.menu,
                index: menu.index as u32,
            },
        ),
    );
    if menu.menu == Some(ChatComposerMenuKind::Branch) {
        commands.trigger(vmux_ecs::UiEvent {
            page: webview,
            payload: ChatBranchesRequest,
        });
    }
}

fn move_history(
    trigger: On<CommandDispatch>,
    older: Query<(), With<ChatHistoryOlderBinding>>,
    newer: Query<(), With<ChatHistoryNewerBinding>>,
    views: Query<(&ChatTranscriptProjection, &ChatSnapshotProjection), With<SessionView>>,
    mut commands: Commands,
) {
    let command = trigger.event().command;
    let direction = if older.contains(command) {
        PromptHistoryDirection::Older
    } else if newer.contains(command) {
        PromptHistoryDirection::Newer
    } else {
        return;
    };
    let caller = trigger.event().invocation.caller;
    let Ok((transcript, snapshot)) = views.get(caller) else {
        return;
    };
    let mut history = Vec::new();
    for item in &transcript.state.items {
        let ChatItem::User { text, .. } = item else {
            continue;
        };
        if !text.trim().is_empty() {
            history.push(text.clone());
        }
    }
    for prompt in &snapshot.0.queued {
        if !prompt.text.trim().is_empty() {
            history.push(prompt.text.clone());
        }
    }
    commands.trigger(ComposerRecallHistory {
        target: caller,
        history,
        direction,
    });
}
