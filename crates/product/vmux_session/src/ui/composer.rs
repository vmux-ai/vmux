use self::menu::{CommandMenu, MediaMenu, ResumeMenu};
use self::options::{ChatComposerMenus, ChatModelMenu};
use super::approval::ChoiceList;
use super::error::ChatFeedback;
use super::keys::ChatKeys;
use super::state::Chat;
use super::transcript::QueuedPrompts;
use crate::event::{
    ChatComposerMenuKind, ChatComposerMenuRequest, ChatDismissSelectorRequest,
    ChatListChooseRequest, ChatListKind, ChatListSelectionChanged, ChatPasteMedia, ChatPickFiles,
    ChatRemoveAttachment, ChatStop, ToggleSessionMcpServer,
};
use dioxus::prelude::*;
use vmux_api::space::{ProjectDirectoryMatch, ProjectRow};
use vmux_ui::agent_accent::AgentAccent;
use vmux_ui::components::composer::{
    PROMPT_INPUT_ID, PromptComposer, PromptComposerMode, PromptFocus,
};
use vmux_ui::components::composer_bar::{ComposerBar, ComposerChip, ComposerChipVisual};
use vmux_ui::components::mcp_menu::McpMenu;
use vmux_ui::focus::FocusClaim;
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};

#[component]
pub(super) fn ChatDock(chat: Chat) -> Element {
    let setup_pending = (chat.setup_pending)();
    let in_use = (chat.in_use)();
    let show_scroll_bottom = !setup_pending
        && !chat.snapshot.value.read().transcript_loading
        && !(chat.transcript.at_bottom)()
        && !chat.root.read().transcript.items.is_empty();
    let active_selector = chat.selector.read().active;
    rsx! {
        super::surface::Dock {
            if show_scroll_bottom {
                ScrollToBottomButton { chat }
            }
            if setup_pending {
                super::setup::Controls { chat }
            } else {
                if !in_use {
                    if active_selector == Some(ChatListKind::Media) {
                        MediaMenu { chat }
                    }
                    if active_selector == Some(ChatListKind::Command) {
                        CommandMenu { chat }
                    }
                    if active_selector == Some(ChatListKind::Mcp) {
                        McpMenu {
                            state: chat.mcp.read().clone(),
                            entries: chat.selector.read().mcp_servers.clone(),
                            selected: (chat.list_selection)(),
                            disabled_servers: chat.mcp_scope.read().disabled_servers.clone(),
                            connectors_url: Some("vmux://tools/connectors".to_string()),
                            on_toggle_session: move |id| {
                                let _ = send(&ToggleSessionMcpServer { id });
                                () = <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into())));
                            },
                            on_select: move |index| {
                                let _ = send(&ChatListChooseRequest {
                                    index: index as u32,
                                });
                            },
                            on_hover: move |index| {
                                let _ = send(&ChatListSelectionChanged {
                                    index: index as u32,
                                });
                            },
                            on_dismiss: move |()| {
                                let _ = send(&ChatDismissSelectorRequest);
                            },
                        }
                    }
                    if active_selector == Some(ChatListKind::Session) {
                        ResumeMenu { chat }
                    }
                    if active_selector == Some(ChatListKind::Model) {
                        ChatModelMenu { chat }
                    }
                }
                ChatComposerMenus { chat }
                ChoiceList { chat }
                QueuedPrompts { chat }
                ChatFeedback { chat,
                    ChatComposer { chat }
                }
            }
        }
    }
}

#[component]
fn ScrollToBottomButton(chat: Chat) -> Element {
    let label = translate("agent-scroll-to-bottom");
    rsx! {
        button {
            r#type: "button",
            class: "absolute -top-10 left-1/2 z-30 flex h-7 -translate-x-1/2 cursor-pointer items-center gap-1 rounded-full border border-border bg-card/95 px-2.5 text-xs font-medium text-muted-foreground shadow-sm backdrop-blur-sm transition hover:bg-card hover:text-foreground",
            title: "{label}",
            aria_label: "{label}",
            onclick: move |_| chat.transcript.jump_to_bottom.call(()),
            LineIconView { icon: LineIcon::ArrowDown, class: "h-3.5 w-3.5".to_string() }
            span { "{label}" }
        }
    }
}

#[component]
fn ChatComposer(chat: Chat) -> Element {
    let (agent_id, accent_color, streaming, choice_pending, queued_empty) = {
        let snapshot = chat.snapshot.value.read();
        (
            snapshot.agent_id.clone(),
            snapshot.accent_color.clone(),
            snapshot.streaming,
            snapshot.choice_pending,
            snapshot.queued.is_empty(),
        )
    };
    let accent = AgentAccent::from(agent_id.as_str());
    let keys = use_context::<ChatKeys>();
    let in_use = (chat.in_use)();
    let drafted = chat.root.read().composer_draft.clone();
    let mode = if streaming && queued_empty {
        PromptComposerMode::Stop
    } else {
        PromptComposerMode::Send
    };
    let action_title = if streaming && !queued_empty {
        translate("agent-send-all-queued")
    } else if streaming {
        translate("common-stop")
    } else {
        translate("agent-send")
    };
    let action_enabled = !in_use
        && !choice_pending
        && (streaming
            || !drafted.trim().is_empty()
            || !chat.attachments.read().attachments.is_empty());
    rsx! {
        PromptComposer {
            shared_transition: true,
            disabled: in_use,
            show_send_button: false,
            value: drafted,
            preview: String::new(),
            attachments: chat.root.read().composer_media.attachments.clone(),
            placeholder: if in_use { translate("sessions-busy-title") } else if choice_pending { translate("agent-choose-option") } else { translate("command-composer-placeholder") },
            accent_color,
            accent_gradient: accent.grad.to_string(),
            footer: Some(rsx! {
                ComposerFooter { chat }
            }),
            mode,
            action_title,
            action_enabled,
            on_input: move |value| chat.edit_draft.call(value),
            on_keydown: move |event| keys.on_prompt_keydown.call(event),
            on_paste: move |_| {
                let _ = send(&ChatPasteMedia);
            },
            on_attach: move |_| {
                let _ = send(&ChatPickFiles);
            },
            on_remove_attachment: move |index: usize| {
                let attachments = chat.attachments.read();
                let Some(attachment) = attachments.attachments.get(index) else {
                    return;
                };
                let _ = send(&ChatRemoveAttachment {
                    path: attachment.path.clone(),
                });
            },
            on_action: move |_| {
                if chat.snapshot.value.read().streaming {
                    let _ = send(&ChatStop);
                } else if chat.selector.read().active == Some(ChatListKind::Mcp) {
                    let _ = send(&ChatListChooseRequest {
                        index: (chat.list_selection)() as u32,
                    });
                } else {
                    chat.submit.call(());
                }
            },
        }
    }
}

#[component]
fn ComposerFooter(chat: Chat) -> Element {
    let context = chat.composer.value.read().clone();
    let (active_subagents, active_tasks) = {
        let root = chat.root.read();
        (
            root.transcript.active_subagents,
            root.transcript.active_tasks,
        )
    };
    let (header_name, agent_icon, agent_id, queued_count) = {
        let snapshot = chat.snapshot.value.read();
        (
            snapshot.header_name.clone(),
            snapshot.agent_icon.clone(),
            snapshot.agent_id.clone(),
            snapshot.queued.len(),
        )
    };
    let agent_chip = ComposerChip {
        label: header_name.clone(),
        title: header_name,
        visual: ComposerChipVisual::Agent {
            icon: agent_icon.into(),
            seed: agent_id,
        },
        ..ComposerChip::default()
    };
    let mut status = (chat.status)();
    let loading_chip = ComposerChip {
        loading: true,
        ..ComposerChip::default()
    };
    let mut model = if !(chat.model.ready)() {
        Some(loading_chip.clone())
    } else {
        let model_state = chat.model.value.read();
        let name = model_state.current_model_name.clone();
        if name.is_empty() {
            None
        } else {
            let label = match model_state.current_model_id == model_state.default_model_id {
                true => translate_with(
                    "agent-option-default",
                    &[("value", TranslationValue::String(&name))],
                ),
                false => name,
            };
            let open = EventHandler::new(move |()| {
                chat.edit_draft.call("/model ".to_string());
                () = <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into())));
            });
            Some(ComposerChip {
                label,
                title: translate("agent-change-model"),
                on_open: Some(open),
                ..ComposerChip::default()
            })
        }
    };
    let mut effort = if !(chat.model.ready)() {
        Some(loading_chip.clone())
    } else {
        let effort_state = chat.model.value.read();
        if effort_state.effort_levels.is_empty() {
            None
        } else {
            let selected = effort_state.effort_current.clone();
            let label = match selected.is_empty() {
                false => selected,
                true => translate_with(
                    "agent-option-default",
                    &[(
                        "value",
                        TranslationValue::String(&effort_state.effort_default),
                    )],
                ),
            };
            let open = EventHandler::new(move |()| {
                if !matches!(
                    chat.selector.read().active,
                    None | Some(
                        ChatListKind::Approval | ChatListKind::Choice | ChatListKind::Composer
                    )
                ) {
                    let _ = send(&ChatDismissSelectorRequest);
                }
                let _ = send(&ChatComposerMenuRequest {
                    menu: Some(ChatComposerMenuKind::Effort),
                    index: 0,
                });
                () = <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into())));
            });
            Some(ComposerChip {
                label,
                title: translate("agent-effort-tooltip"),
                on_open: Some(open),
                ..ComposerChip::default()
            })
        }
    };
    let mut permission = {
        let state = chat.mode.read();
        if state.modes.is_empty() {
            None
        } else {
            let current = state
                .modes
                .iter()
                .find(|mode| mode.id == state.current_mode_id);
            let label = current
                .map(|mode| mode.name.clone())
                .unwrap_or_else(|| state.current_mode_id.clone());
            let title = current
                .and_then(|mode| mode.description.clone())
                .filter(|description| !description.is_empty())
                .unwrap_or_else(|| translate("composer-permission-change"));
            let selected = state
                .modes
                .iter()
                .position(|mode| mode.id == state.current_mode_id)
                .unwrap_or(0);
            let open = EventHandler::new(move |()| {
                if !matches!(
                    chat.selector.read().active,
                    None | Some(
                        ChatListKind::Approval | ChatListKind::Choice | ChatListKind::Composer
                    )
                ) {
                    let _ = send(&ChatDismissSelectorRequest);
                }
                let _ = send(&ChatComposerMenuRequest {
                    menu: Some(ChatComposerMenuKind::Permission),
                    index: selected as u32,
                });
                () = <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into())));
            });
            Some(ComposerChip {
                label,
                title,
                on_open: Some(open),
                ..ComposerChip::default()
            })
        }
    };
    let project_seed =
        match Option::<&ProjectRow>::from(ProjectDirectoryMatch(&context.projects, &context.cwd)) {
            Some(project) => project.as_ref(),
            None => context.cwd.as_str(),
        };
    let project = if !(chat.composer.ready)() {
        Some(loading_chip)
    } else if context.cwd.is_empty() {
        None
    } else {
        Some(ComposerChip {
            label: context.workspace_name.clone(),
            title: context.cwd.clone(),
            visual: if project_seed.is_empty() {
                ComposerChipVisual::Kind
            } else {
                ComposerChipVisual::Identity {
                    seed: project_seed.to_string(),
                }
            },
            ..ComposerChip::default()
        })
    };
    let branch = (!context.branch.is_empty()).then(|| ComposerChip {
        label: context.branch.clone(),
        title: context.branch.clone(),
        visual: ComposerChipVisual::Identity {
            seed: context.branch.clone(),
        },
        ..ComposerChip::default()
    });
    if (chat.in_use)() {
        status.clear();
        for chip in [&mut model, &mut effort, &mut permission]
            .into_iter()
            .flatten()
        {
            chip.disabled = true;
            chip.on_open = None;
        }
    }
    rsx! {
        ComposerBar {
            opened: (chat.opened_menu)(),
            agent: Some(agent_chip),
            model,
            effort,
            permission,
            project,
            branch,
            live_view: None,
            is_git_repo: context.is_git_repo,
            workspace_known: context.workspace_selected,
            uncommitted: 0,
            ahead: 0,
            status,
            active_subagents: active_subagents as usize,
            active_tasks: active_tasks as usize,
            queued_count,
        }
    }
}

mod menu;
pub(crate) mod options;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{
        ChatComposerMenuKind, ChatComposerMenuRequest, ChatComposerMenuState, ChatSnapshot,
        ComposerContext,
    };
    use crate::state::{ChatUiState, ChatUiStatePatch};
    use crate::ui::keys::use_chat_keys;
    use crate::ui::state::use_chat;
    use dioxus::core::VirtualDom;
    use dioxus_html::SerializedHtmlEventConverter;
    use rkyv::rancor;
    use std::{cell::RefCell, rc::Rc};
    use tokio::runtime::Builder;
    use vmux_api::{BinEvent, UiStateFrame};
    use vmux_contract::event::ProjectRow;
    use vmux_ui::hooks::use_ui_state;
    use vmux_ui::transport::{BytesListener, HostBinding, PageHost};

    #[component]
    fn LockedComposer() -> Element {
        use_ui_state::<ChatUiState>();
        let chat = use_chat("locked-session".into());
        let keys = use_chat_keys(chat);
        use_context_provider(|| keys);
        rsx! { ChatDock { chat } }
    }

    #[derive(Default)]
    struct ComposerHost {
        listeners: RefCell<Vec<BytesListener>>,
        menus: RefCell<Vec<Option<ChatComposerMenuKind>>>,
    }

    impl ComposerHost {
        fn binding(self: &Rc<Self>) -> HostBinding {
            let send_host = Rc::clone(self);
            let listen_host = Rc::clone(self);
            HostBinding::from(PageHost {
                send: Box::new(move |id, bytes| {
                    if id == ChatComposerMenuRequest::id() {
                        let request =
                            rkyv::from_bytes::<ChatComposerMenuRequest, rancor::Error>(bytes)
                                .unwrap();
                        send_host.menus.borrow_mut().push(request.menu);
                    }
                    Ok(())
                }),
                listen: Box::new(move |id, listener| {
                    if id == ChatUiState::id() {
                        listen_host.listeners.borrow_mut().push(listener);
                    }
                    Ok(())
                }),
                ..PageHost::default()
            })
        }
        fn show(&self, menu: Option<ChatComposerMenuKind>) {
            let frame = UiStateFrame::<ChatUiState, ChatUiStatePatch>::Snapshot(ChatUiState {
                snapshot: ChatSnapshot {
                    status: "errored".into(),
                    error: "thread_active_writer".into(),
                    header_name: "Codex".into(),
                    agent_id: "codex".into(),
                    ..Default::default()
                },
                snapshot_ready: true,
                composer_ready: true,
                composer_draft: "Unsent draft".into(),
                composer: ComposerContext {
                    cwd: "/tmp/current".into(),
                    workspace_name: "Current project".into(),
                    branch: "feature/current".into(),
                    workspace_selected: true,
                    can_manage_workspace: true,
                    projects: vec![
                        ProjectRow {
                            path: "/tmp/current".into(),
                            label: "Current project".into(),
                            is_active: true,
                            ..Default::default()
                        },
                        ProjectRow {
                            path: "/tmp/other".into(),
                            label: "Another project".into(),
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                },
                composer_menu: ChatComposerMenuState { menu, index: 0 },
                ..Default::default()
            });
            let bytes = rkyv::to_bytes::<rancor::Error>(&frame).unwrap();
            for listener in &mut *self.listeners.borrow_mut() {
                listener(&bytes);
            }
        }
    }

    #[test]
    fn busy_sessions_keep_drafts_and_show_their_own_workspace_without_selectors() {
        let runtime = Builder::new_current_thread().enable_time().build().unwrap();
        let _runtime = runtime.enter();
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let host = Rc::new(ComposerHost::default());
        let mut dom = VirtualDom::new(LockedComposer);
        dom.provide_root_context(host.binding());
        dom.rebuild_in_place();
        dom.render_immediate_to_vec();
        host.show(None);
        dom.render_immediate_to_vec();
        dom.render_immediate_to_vec();
        let title = format!("{} · /tmp/current", translate("agent-project-choose"));
        let html = dioxus_ssr::render(&dom);
        assert!(!html.contains(&title), "{html}");
        assert!(!html.contains("Another project"), "{html}");
        assert!(html.contains("Current project"), "{html}");
        assert!(html.contains("feature/current"), "{html}");
        assert!(host.menus.borrow().is_empty());
        assert!(html.contains("Unsent draft"));
        let textarea = html
            .split("<textarea")
            .nth(1)
            .unwrap()
            .split('>')
            .next()
            .unwrap();
        assert!(textarea.contains("disabled"));
        let label = translate("sessions-busy-title");
        assert!(
            !html.contains(&format!(">{label}<")),
            "the composer footer repeats the busy notice"
        );
    }
}
