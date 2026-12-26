use dioxus::prelude::*;
use vmux_ui::hooks::send;
use vmux_ui::{ConfirmDialog, ToastHost, ToastItem, ToastPosition, ToastTone};

use super::state::LayoutUi;
use crate::event::{
    DismissToastUiRequest, FeedbackConfirmPrompt, FeedbackToastSeverity, FeedbackUiState,
    LayoutOverlayEvent, LayoutOverlayKind, ResolveConfirmPromptUiRequest,
    TriggerToastActionUiRequest,
};

#[component]
pub(super) fn FeedbackShell() -> Element {
    let feedback = LayoutUi::current().use_selector(|state| state.feedback.clone())();
    rsx! {
        FeedbackShellView { feedback }
    }
}

#[component]
fn FeedbackShellView(feedback: FeedbackUiState) -> Element {
    let mut items = Vec::with_capacity(feedback.toasts.len());
    for row in &feedback.toasts {
        let tone = match row.severity {
            FeedbackToastSeverity::Info => ToastTone::Info,
            FeedbackToastSeverity::Success => ToastTone::Success,
            FeedbackToastSeverity::Warning => ToastTone::Warning,
            FeedbackToastSeverity::Error => ToastTone::Error,
        };
        items.push(ToastItem {
            id: row.id.to_string(),
            title: row.title.clone(),
            detail: row.detail.clone(),
            tone,
            action_label: row.action_label.clone(),
        });
    }
    rsx! {
        ToastHost {
            items,
            position: ToastPosition::BottomRight,
            on_dismiss: move |id: String| {
                if let Ok(id) = id.parse::<u64>() {
                    let _ = send(&DismissToastUiRequest { id });
                }
            },
            on_action: Some(EventHandler::new(move |id: String| {
                if let Ok(id) = id.parse::<u64>() {
                    let _ = send(&TriggerToastActionUiRequest { id });
                }
            })),
        }
        if let Some(prompt) = feedback.confirm {
            ConfirmPromptOverlay { key: "confirm-{prompt.id}", prompt }
        }
    }
}

#[component]
fn ConfirmPromptOverlay(prompt: FeedbackConfirmPrompt) -> Element {
    let confirm_id = prompt.id;
    let cancel_id = prompt.id;
    let overlay_id = format!("feedback-confirm-{}", prompt.id);
    let opened = overlay_id.clone();
    use_effect(move || {
        let _ = send(&LayoutOverlayEvent {
            id: opened.clone(),
            active: true,
            kind: LayoutOverlayKind::Panel,
        });
    });
    use_drop(move || {
        let _ = send(&LayoutOverlayEvent {
            id: overlay_id,
            active: false,
            kind: LayoutOverlayKind::Panel,
        });
    });

    rsx! {
        div { class: "pointer-events-auto",
            ConfirmDialog {
                open: true,
                title: prompt.title,
                body: prompt.body,
                confirm_label: prompt.confirm_label,
                cancel_label: prompt.cancel_label,
                destructive: prompt.destructive,
                on_confirm: move |_| {
                    let _ = send(&ResolveConfirmPromptUiRequest {
                        id: confirm_id,
                        confirmed: true,
                    });
                },
                on_cancel: Some(EventHandler::new(move |_| {
                    let _ = send(&ResolveConfirmPromptUiRequest {
                        id: cancel_id,
                        confirmed: false,
                    });
                })),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::FeedbackToastRow;
    use dioxus::core::{AttributeValue, Event, Mutation, VirtualDom};
    use dioxus_html::{EventData, SerializedHtmlEventConverter, SerializedMouseData};
    use std::cell::RefCell;
    use std::rc::Rc;
    use vmux_api::BinEvent;
    use vmux_ui::transport::{HostBinding, PageHost};

    #[derive(Default)]
    struct RecordedEvents {
        dismissed: Vec<u64>,
        acted: Vec<u64>,
        resolved: Vec<(u64, bool)>,
    }

    fn host_binding(recorded: &Rc<RefCell<RecordedEvents>>) -> HostBinding {
        let recorded = Rc::clone(recorded);
        HostBinding::new(PageHost {
            send: Box::new(move |id, bytes| {
                if id == DismissToastUiRequest::id() {
                    let event =
                        rkyv::from_bytes::<DismissToastUiRequest, rkyv::rancor::Error>(bytes)
                            .unwrap();
                    recorded.borrow_mut().dismissed.push(event.id);
                } else if id == TriggerToastActionUiRequest::id() {
                    let event =
                        rkyv::from_bytes::<TriggerToastActionUiRequest, rkyv::rancor::Error>(bytes)
                            .unwrap();
                    recorded.borrow_mut().acted.push(event.id);
                } else if id == ResolveConfirmPromptUiRequest::id() {
                    let event = rkyv::from_bytes::<
                        ResolveConfirmPromptUiRequest,
                        rkyv::rancor::Error,
                    >(bytes)
                    .unwrap();
                    recorded
                        .borrow_mut()
                        .resolved
                        .push((event.id, event.confirmed));
                }
                Ok(())
            }),
            ..PageHost::default()
        })
    }

    #[test]
    fn feedback_shell_renders_toasts_and_confirm_dialog_and_emits_typed_requests() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let recorded = Rc::new(RefCell::new(RecordedEvents::default()));
        let feedback = FeedbackUiState {
            toasts: vec![FeedbackToastRow {
                id: 7,
                severity: FeedbackToastSeverity::Warning,
                title: "Tab closed".into(),
                detail: Some("Archived".into()),
                action_label: Some("Undo".into()),
            }],
            confirm: Some(FeedbackConfirmPrompt {
                id: 11,
                title: "Delete workspace".into(),
                body: "Removes local metadata.".into(),
                confirm_label: "Delete".into(),
                cancel_label: "Cancel".into(),
                destructive: true,
            }),
        };

        let mut dom =
            VirtualDom::new_with_props(FeedbackShellView, FeedbackShellViewProps { feedback });
        dom.provide_root_context(host_binding(&recorded));
        let rendered = dom.rebuild_to_vec();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("data-vmux-toast-host"), "{html}");
        assert!(html.contains("data-vmux-confirm-dialog"), "{html}");
        assert!(html.contains("Tab closed"), "{html}");
        assert!(html.contains("Delete workspace"), "{html}");

        let find_by_attr = |attr: &str, value: Option<&str>| {
            rendered.edits.iter().find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name,
                    value: attr_value,
                    id,
                    ..
                } if *name == attr => match (value, attr_value) {
                    (None, _) => Some(*id),
                    (Some(expected), AttributeValue::Text(actual)) if actual == expected => {
                        Some(*id)
                    }
                    _ => None,
                },
                _ => None,
            })
        };

        let click = || {
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            )
        };
        let action_btn =
            find_by_attr("data-vmux-toast-action", Some("7")).expect("toast action button");
        let dismiss_btn =
            find_by_attr("data-vmux-toast-dismiss", Some("7")).expect("toast dismiss button");
        let accept_btn =
            find_by_attr("data-vmux-confirm-accept", None).expect("confirm accept button");
        let cancel_btn =
            find_by_attr("data-vmux-confirm-cancel", None).expect("confirm cancel button");

        dom.runtime().handle_event("click", click(), action_btn);
        dom.runtime().handle_event("click", click(), dismiss_btn);
        dom.runtime().handle_event("click", click(), accept_btn);
        dom.runtime().handle_event("click", click(), cancel_btn);
        dom.render_immediate_to_vec();

        let recorded = recorded.borrow();
        assert_eq!(recorded.acted, vec![7]);
        assert_eq!(recorded.dismissed, vec![7]);
        assert_eq!(recorded.resolved, vec![(11, true), (11, false)]);
    }
}
