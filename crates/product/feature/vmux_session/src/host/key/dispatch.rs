use bevy_app::{App, Plugin};
use bevy_cef::prelude::UiInput;
use bevy_ecs::prelude::*;
use vmux_api::mcp::{McpServerSelectionRequest, McpServerStatus};
use vmux_api::prompt_media::InlineMediaQuery;
use vmux_command::CommandDispatch;

use super::super::composer::{ComposerChanged, ComposerState};
use super::super::session::{ChatSnapshotProjection, PendingAgentChoice};
use super::types::{
    ChatListChooseBinding, ChatListSelection, ChatLists, ChoiceNumberBinding, ChooseList,
};
use crate::event::{
    ApprovalDecision, ChatApproval, ChatAttachPaths, ChatChoiceSelected, ChatListChooseRequest,
    ChatListKind, ChatListSelectionState, ChatSlashCommandRequest, ResumeSession, SelectModel,
    ToggleSessionMcpServer,
};
use crate::selector::SelectorMode;

pub(super) struct DispatchPlugin;

impl Plugin for DispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(choose_shortcut)
            .add_observer(choose_from_ui)
            .add_observer(choose)
            .add_observer(choose_number);
    }
}

impl ChatLists<'_, '_> {
    fn choose_selector(
        &self,
        caller: Entity,
        kind: ChatListKind,
        draft: &str,
        selected: usize,
        commands: &mut Commands,
    ) -> Option<Option<String>> {
        match kind {
            ChatListKind::Media => {
                let media = self.media.get(caller).ok()?;
                let entry = media.0.entries.get(selected)?;
                let query = InlineMediaQuery::parse(draft)?;
                let reference = entry.reference();
                let replacement = if entry.is_dir {
                    format!("@{reference}/")
                } else {
                    commands.trigger(vmux_ecs::UiEvent {
                        page: caller,
                        payload: ChatAttachPaths {
                            paths: vec![entry.path.clone()],
                        },
                    });
                    String::new()
                };
                Some(Some(query.replace(draft, &replacement)))
            }
            ChatListKind::Mcp => {
                let state = vmux_ecs::UiStateOps(self.mcp.get(caller).ok()?).current()?;
                if state.pending.is_some() {
                    return None;
                }
                let SelectorMode::Mcp(query) = SelectorMode::from_draft(draft) else {
                    return None;
                };
                let entries = self.mcp_entries(caller, query);
                let server = entries.get(selected)?;
                let id = server.id.clone();
                if server.status == McpServerStatus::Configured && !state.selected.contains(&id) {
                    commands.trigger(vmux_ecs::UiEvent {
                        page: caller,
                        payload: ToggleSessionMcpServer { id },
                    });
                } else {
                    commands.trigger(vmux_ecs::UiEvent {
                        page: caller,
                        payload: McpServerSelectionRequest { id },
                    });
                }
                Some(None)
            }
            ChatListKind::Session => {
                let sessions = self.resumes.get(caller).ok()?;
                let session = sessions.0.sessions.get(selected)?;
                commands.trigger(vmux_ecs::UiEvent {
                    page: caller,
                    payload: ResumeSession {
                        kind: session.kind.clone(),
                        sid: session.sid.clone(),
                        cwd: session.cwd.clone(),
                        open: None,
                    },
                });
                Some(Some(String::new()))
            }
            ChatListKind::Model => {
                let models = self.models.get(caller).ok()?;
                let SelectorMode::Models(query) = SelectorMode::from_draft(draft) else {
                    return None;
                };
                let models = super::super::model::ModelPickerProjectionOps(models).filtered(query);
                let model = models.get(selected)?;
                commands.trigger(vmux_ecs::UiEvent {
                    page: caller,
                    payload: SelectModel {
                        model_id: model.id.clone(),
                    },
                });
                Some(Some(String::new()))
            }
            ChatListKind::Command => {
                let command = self.commands.get(caller).ok()?;
                let SelectorMode::Commands(query) = SelectorMode::from_draft(draft) else {
                    return None;
                };
                let commands_list =
                    super::super::model::SlashCommandProjectionOps(command).filtered(query);
                let command = commands_list.get(selected)?;
                commands.trigger(vmux_ecs::UiEvent {
                    page: caller,
                    payload: ChatSlashCommandRequest {
                        command: command.command,
                    },
                });
                Some(None)
            }
            _ => None,
        }
    }
}

fn choose_shortcut(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<ChatListChooseBinding>>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event().command) {
        return;
    }
    commands.trigger(ChooseList {
        target: trigger.event().invocation.caller,
        index: None,
    });
}

fn choose_from_ui(trigger: On<vmux_ecs::UiEvent<ChatListChooseRequest>>, mut commands: Commands) {
    commands.trigger(ChooseList {
        target: trigger.event().page,
        index: Some(trigger.event().payload.index as usize),
    });
}

fn choose(
    trigger: On<ChooseList>,
    lists: ChatLists,
    mut composers: Query<&mut ComposerState>,
    mut selections: Query<&mut ChatListSelection>,
    mut commands: Commands,
) {
    let caller = trigger.event_target();
    let Ok(mut composer) = composers.get_mut(caller) else {
        return;
    };
    let Some(list) = lists.active(
        caller,
        super::super::composer::ComposerStateOps(&composer).draft(),
    ) else {
        return;
    };
    let Ok(mut selection) = selections.get_mut(caller) else {
        return;
    };
    let kind = list.kind;
    let selected = if let Some(index) = trigger.event().index {
        super::types::ChatListSelectionMut(&mut selection).update(&list, index);
        commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
                caller,
                &ChatListSelectionState {
                    kind,
                    index: selection.index as u32,
                },
            ),
        );
        selection.index
    } else {
        *super::types::ChatListSelectionMut(&mut selection).current(&list)
    };
    let mut close_menu = false;
    let mut change_composer = None;
    match kind {
        ChatListKind::Approval => {
            let Ok(snapshot) = lists.snapshots.get(caller) else {
                return;
            };
            let Some(approval) = &snapshot.0.approval else {
                return;
            };
            let decision = match selected {
                0 => ApprovalDecision::Allow,
                1 => ApprovalDecision::AllowAlways,
                2 => ApprovalDecision::Deny,
                _ => return,
            };
            commands.trigger(vmux_ecs::UiEvent {
                page: caller,
                payload: ChatApproval {
                    call_id: approval.call_id.clone(),
                    decision,
                },
            });
        }
        ChatListKind::Choice => {
            commands.trigger(UiInput {
                webview: caller,
                payload: ChatChoiceSelected {
                    index: selected as u32,
                },
            });
        }
        ChatListKind::Composer => {
            if !lists.choose_composer_menu(caller, selected, &mut commands) {
                return;
            }
            close_menu = true;
        }
        ChatListKind::Media
        | ChatListKind::Mcp
        | ChatListKind::Session
        | ChatListKind::Model
        | ChatListKind::Command => {
            let Some(next) = lists.choose_selector(
                caller,
                kind,
                super::super::composer::ComposerStateOps(&composer).draft(),
                selected,
                &mut commands,
            ) else {
                return;
            };
            change_composer = next;
        }
    }
    if close_menu {
        lists.finish_composer_menu(caller, &mut selection, &mut composer, &mut commands);
    }
    if let Some(draft) = change_composer {
        let effect = super::super::composer::ComposerStateMut(&mut composer).effect(draft, true);
        commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(caller, &effect),
        );
        commands.trigger(ComposerChanged::new(caller));
    }
}

fn choose_number(
    trigger: On<CommandDispatch>,
    bindings: Query<&ChoiceNumberBinding>,
    choices: Query<&PendingAgentChoice>,
    snapshots: Query<&ChatSnapshotProjection>,
    mut commands: Commands,
) {
    let Ok(binding) = bindings.get(trigger.event().command) else {
        return;
    };
    let caller = trigger.event().invocation.caller;
    if let Ok(snapshot) = snapshots.get(caller)
        && let Some(approval) = &snapshot.0.approval
    {
        let decision = match binding.0 {
            0 => ApprovalDecision::Allow,
            1 => ApprovalDecision::AllowAlways,
            2 => ApprovalDecision::Deny,
            _ => return,
        };
        commands.trigger(vmux_ecs::UiEvent {
            page: caller,
            payload: ChatApproval {
                call_id: approval.call_id.clone(),
                decision,
            },
        });
        return;
    }
    let Ok(choice) = choices.get(caller) else {
        return;
    };
    if binding.0 as usize >= choice.options.len() {
        return;
    }
    commands.trigger(UiInput {
        webview: caller,
        payload: ChatChoiceSelected { index: binding.0 },
    });
}
