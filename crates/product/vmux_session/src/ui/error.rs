use super::state::Chat;
use crate::event::ChatRetrySession;
use crate::platform::ONBOARDING_SETUP_URL;
use crate::{Failure, FailureKind};
use dioxus::core::Task;
use dioxus::prelude::*;
use vmux_ui::components::api_key::ApiKeyEntry;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::composer::ComposerFrame;
use vmux_ui::components::notice::{Notice, NoticeKind};
use vmux_ui::hooks::{UiStateBinding, send};
use vmux_ui::i18n::translate;
use vmux_ui::navigation::PageNavigation;
use vmux_ui::platform::Platform;

#[component]
pub(super) fn ChatFeedback(chat: Chat, #[props(default = rsx! {})] children: Element) -> Element {
    let message = chat.snapshot.value.read().error.clone();
    let status = (chat.status)();
    let kind = FailureKind::from(&Failure(&message));
    let key_state = try_consume_context::<UiStateBinding<crate::onboarding::KeyEntryUiState>>()
        .map(|binding| binding.state.read().clone())
        .unwrap_or_default();
    let setup_url = ONBOARDING_SETUP_URL.map(str::to_string);
    let mut visible = use_signal(|| true);
    let mut seen = use_signal(|| None::<(String, String)>);
    let mut dismiss_task = use_signal(|| None::<Task>);
    use_drop(move || {
        if let Some(task) = dismiss_task.write().take() {
            task.cancel();
        }
    });
    let observed_message = message.clone();
    let observed_status = status.clone();
    use_effect(use_reactive!(|(observed_message, observed_status)| {
        let identity = (observed_status.clone(), observed_message.clone());
        if seen.peek().as_ref() == Some(&identity) {
            return;
        }
        seen.set(Some(identity));
        visible.set(true);
        if let Some(task) = dismiss_task.write().take() {
            task.cancel();
        }
        let observed_failure = Failure(&observed_message);
        if observed_status == "errored"
            && FailureKind::from(&observed_failure) == FailureKind::Other
            && !bool::from(&observed_failure)
            && Option::<String>::from(&observed_failure).is_none()
        {
            dismiss_task.set(Some(spawn(async move {
                Platform::Sleep(5000).await;
                visible.set(false);
                dismiss_task.set(None);
            })));
        }
    }));
    let shown = status == "errored" && !message.is_empty() && visible();
    let feedback = match kind {
        FailureKind::Busy => rsx! {
            Notice {
                attached: true,
                message: translate("sessions-busy-detail"),
                actions: rsx! {
                    Button { size: ButtonSize::Xs, variant: ButtonVariant::Ghost,
                        aria_label: translate("common-retry"),
                        onclick: move |_| { let _ = send(&ChatRetrySession); },
                        {translate("common-retry")}
                    }
                },
            }
        },
        FailureKind::MissingHistory => rsx! {
            Notice {
                attached: true,
                message: translate("sessions-history-unavailable"),
                kind: NoticeKind::Warning,
                actions: rsx! {
                    Button { size: ButtonSize::Xs, variant: ButtonVariant::Ghost,
                        aria_label: translate("sessions-start"),
                        onclick: move |_| {
                            let () = PageNavigation::from("vmux://start/").into();
                        },
                        {translate("sessions-start")}
                    }
                },
                on_dismiss: move |_| visible.set(false),
            }
        },
        FailureKind::Connection => rsx! {
            Notice {
                attached: true,
                message: translate("sessions-connection-interrupted"),
                kind: NoticeKind::Error,
                actions: rsx! {
                    Button { size: ButtonSize::Xs, variant: ButtonVariant::Ghost,
                        aria_label: translate("common-retry"),
                        onclick: move |_| { let _ = send(&ChatRetrySession); },
                        {translate("common-retry")}
                    }
                },
                on_dismiss: move |_| visible.set(false),
            }
        },
        FailureKind::Setup => rsx! {
            Notice {
                attached: true,
                message: translate("onboarding-setup-failed"),
                kind: NoticeKind::Warning,
                actions: rsx! {
                    if let Some(url) = setup_url {
                        Button { size: ButtonSize::Xs, variant: ButtonVariant::Ghost,
                            aria_label: translate("common-retry"),
                            onclick: move |_| { let _ = send(&ChatRetrySession); },
                            {translate("common-retry")}
                        }
                        Button { size: ButtonSize::Xs, variant: ButtonVariant::Ghost,
                            aria_label: translate("agent-error-open-agents"),
                            onclick: move |_| {
                                let () = PageNavigation::from(url.clone()).into();
                            },
                            {translate("agent-error-open-agents")}
                        }
                    }
                },
                on_dismiss: move |_| visible.set(false),
            }
        },
        FailureKind::Other => rsx! {
            Notice {
                message: Option::<String>::from(&Failure(&message))
                    .unwrap_or_else(|| translate("sessions-operation-failed")),
                kind: NoticeKind::Error, floating: true,
                on_dismiss: move |_| visible.set(false),
            }
        },
    };
    let notice = (shown && kind != FailureKind::Other).then(|| feedback.clone());
    rsx! {
        ComposerFrame { notice,
            if shown && bool::from(&Failure(&message)) && !key_state.key_variable.is_empty() {
                ApiKeyEntry {
                    pending: key_state.pending,
                    failed: key_state.failed,
                    accent_color: chat.snapshot.value.read().accent_color.clone(),
                    on_submit: move |key| { let _ = send(&crate::onboarding::ChatSaveKey { key }); },
                }
            } else {
                {children}
            }
        }
        if shown && kind == FailureKind::Other {
            {feedback}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::ChatSnapshot;
    use crate::state::ChatUiState;
    use dioxus::core::{AttributeValue, Mutation, VirtualDom};
    use dioxus_html::{EventData, SerializedHtmlEventConverter, SerializedMouseData};
    use rkyv::rancor;
    use std::{cell::RefCell, rc::Rc};
    use tokio::runtime::Builder;
    use vmux_api::{BinEvent, UiStateFrame, command_bar::OpenRequest};
    use vmux_ui::hooks::use_ui_state;
    use vmux_ui::transport::{BytesListener, HostBinding, PageHost};

    #[component]
    fn FeedbackPage() -> Element {
        use_ui_state::<ChatUiState>();
        let chat = super::super::state::use_chat("session".into());
        rsx! { ChatFeedback { chat } }
    }

    #[derive(Default)]
    struct FeedbackHost {
        listeners: RefCell<Vec<BytesListener>>,
        requests: RefCell<Vec<String>>,
    }

    impl FeedbackHost {
        fn binding(self: &Rc<Self>) -> HostBinding {
            let send_host = Rc::clone(self);
            let listen_host = Rc::clone(self);
            HostBinding::from(PageHost {
                send: Box::new(move |id, bytes| {
                    if id == ChatRetrySession::id() {
                        send_host.requests.borrow_mut().push("retry".into());
                    } else if id == OpenRequest::id() {
                        let request =
                            rkyv::from_bytes::<OpenRequest, rancor::Error>(bytes).unwrap();
                        send_host.requests.borrow_mut().push(request.value);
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
        fn fail(&self, message: &str) {
            let frame = UiStateFrame::<ChatUiState, crate::state::ChatUiStatePatch>::Snapshot(
                ChatUiState {
                    snapshot: ChatSnapshot {
                        status: "errored".into(),
                        error: message.into(),
                        ..Default::default()
                    },
                    snapshot_ready: true,
                    ..Default::default()
                },
            );
            let bytes = rkyv::to_bytes::<rancor::Error>(&frame).unwrap();
            for listener in &mut *self.listeners.borrow_mut() {
                listener(&bytes);
            }
        }
    }

    #[test]
    fn failures_hide_protocol_details_and_offer_only_relevant_recovery() {
        let runtime = Builder::new_current_thread().enable_time().build().unwrap();
        let _runtime = runtime.enter();
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        for (message, role, label, request) in [
            (
                "Invalid request: {\"reason\":\"thread_active_writer\"}",
                "status",
                "common-retry",
                Some("retry"),
            ),
            (
                "session/load failed: no rollout found for thread id abc",
                "status",
                "sessions-start",
                Some("vmux://start/"),
            ),
            (
                "session/load timed out",
                "alert",
                "common-retry",
                Some("retry"),
            ),
            (
                "agent command not found",
                "status",
                "agent-error-open-agents",
                Some("vmux://start/onboarding/agent"),
            ),
            (
                "operation failed unexpectedly",
                "alert",
                "common-close",
                None,
            ),
        ] {
            let host = Rc::new(FeedbackHost::default());
            let mut dom = VirtualDom::new(FeedbackPage);
            dom.provide_root_context(host.binding());
            dom.rebuild_in_place();
            dom.render_immediate_to_vec();
            host.fail(message);
            let update = dom.render_immediate_to_vec();
            dom.render_immediate_to_vec();
            let html = dioxus_ssr::render(&dom);
            assert!(!html.contains(message), "raw failure leaked: {message}");
            assert!(!html.contains("thread_active_writer"));
            assert!(html.contains(&format!("role=\"{role}\"")), "{html}");
            assert!(html.contains(&translate(label)), "{html}");
            if request != Some("retry")
                && FailureKind::from(&Failure(message)) != FailureKind::Setup
            {
                assert!(!html.contains(&translate("common-retry")));
            }
            let button = update
                .edits
                .iter()
                .find_map(|edit| match edit {
                    Mutation::SetAttribute {
                        name: "aria-label",
                        value: AttributeValue::Text(value),
                        id,
                        ..
                    } if value == &translate(label) => Some(*id),
                    _ => None,
                })
                .expect("feedback must offer recovery or dismissal");
            dom.runtime().handle_event(
                "click",
                Event::new(
                    EventData::Mouse(SerializedMouseData::default()).into_any(),
                    true,
                ),
                button,
            );
            dom.render_immediate_to_vec();
            assert_eq!(
                *host.requests.borrow(),
                request.into_iter().collect::<Vec<_>>()
            );
            if request.is_none() {
                assert!(!dioxus_ssr::render(&dom).contains("role=\"alert\""));
            }
        }
    }
}
