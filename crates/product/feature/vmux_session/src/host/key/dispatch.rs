use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_api::mcp::{McpServerSelectionRequest, McpServerStatus};
use vmux_api::prompt_media::InlineMediaQuery;
use vmux_feature::command::{CommandBindingPlugin, CommandDispatch};

use super::super::composer::{ComposerApply, ComposerState};
use super::super::session::{ChatSnapshotProjection, PendingAgentChoice};
use super::types::{
    ChatListChooseBinding, ChatListSelection, ChatLists, ChoiceNumberBinding, ChooseList,
    DismissSelector,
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
        app.add_plugins(CommandBindingPlugin {
            registrations: &[
                ChatListChooseBinding::COMMAND_BINDING,
                ChoiceNumberBinding::COMMAND_BINDING,
            ],
        })
        .add_observer(choose_shortcut)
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
                let state = self.mcp.get(caller).ok()?.retained.as_ref()?;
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
                let SelectorMode::Models(query) = SelectorMode::from_draft(draft) else {
                    return None;
                };
                let models = self.model_entries(caller, query);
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
                let SelectorMode::Commands(query) = SelectorMode::from_draft(draft) else {
                    return None;
                };
                let commands_list = self.command_entries(caller, query);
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
    composers: Query<&ComposerState>,
    mut selections: Query<&mut ChatListSelection>,
    mut commands: Commands,
) {
    let caller = trigger.event_target();
    let Ok(draft) = composers.get(caller).map(|c| c.draft.clone()) else {
        return;
    };
    let Some(list) = lists.active(caller, &draft) else {
        return;
    };
    let Ok(mut selection) = selections.get_mut(caller) else {
        return;
    };
    let kind = list.kind;
    let same_list = selection.kind == Some(kind)
        && selection.composer_menu == list.composer_menu
        && selection.identity == list.identity;
    if trigger.event().index.is_some() || !same_list {
        selection.kind = Some(kind);
        selection.composer_menu = list.composer_menu;
        selection.identity.clone_from(&list.identity);
    }
    let next_index = trigger.event().index.unwrap_or(if same_list {
        selection.index
    } else {
        list.initial
    });
    selection.index = next_index.min(list.len.saturating_sub(1));
    let selected = selection.index;
    if trigger.event().index.is_some() {
        commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
                caller,
                &ChatListSelectionState {
                    kind,
                    index: selected as u32,
                },
            ),
        );
    }
    match kind {
        ChatListKind::Approval => {
            let Some(approval) = lists
                .snapshots
                .get(caller)
                .ok()
                .and_then(|s| s.0.approval.as_ref())
            else {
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
            commands.trigger(vmux_ecs::UiEvent {
                page: caller,
                payload: ChatChoiceSelected {
                    index: selected as u32,
                },
            });
        }
        ChatListKind::Composer => {
            if lists.choose_composer_menu(caller, selected, &mut commands) {
                commands.trigger(DismissSelector { target: caller });
            }
        }
        ChatListKind::Media
        | ChatListKind::Mcp
        | ChatListKind::Session
        | ChatListKind::Model
        | ChatListKind::Command => {
            if let Some(Some(next_draft)) =
                lists.choose_selector(caller, kind, &draft, selected, &mut commands)
            {
                commands.trigger(ComposerApply {
                    target: caller,
                    draft: next_draft,
                    focus: true,
                    notify: true,
                });
            }
        }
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
    commands.trigger(vmux_ecs::UiEvent {
        page: caller,
        payload: ChatChoiceSelected { index: binding.0 },
    });
}
