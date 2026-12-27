use crate::components::alert_dialog::{
    AlertDialogActions, AlertDialogContent, AlertDialogDescription, AlertDialogRoot,
    AlertDialogTitle,
};
use crate::components::button::{Button, ButtonSize, ButtonVariant};
use crate::i18n::translate;
#[cfg(feature = "tui")]
use crate::primitives::{Modal, Row, Text};
#[cfg(feature = "tui")]
use crate::surface::{
    Renderer, SemanticTone, SurfaceJustify, SurfaceKeyCode, SurfaceKeyEvent, use_renderer,
};
use dioxus::prelude::*;

#[component]
pub fn ConfirmDialog(
    open: bool,
    title: String,
    #[props(default)] description: String,
    #[props(default)] description_class: String,
    #[props(default)] confirm_label: String,
    #[props(default)] cancel_label: String,
    #[props(default = true)] destructive: bool,
    #[props(default = ButtonSize::Xs)] button_size: ButtonSize,
    #[props(default = ButtonVariant::Ghost)] cancel_variant: ButtonVariant,
    #[props(default = "max-w-[360px] p-4".to_string())] class: String,
    #[props(default = rsx! {})] children: Element,
    on_confirm: EventHandler<()>,
    on_cancel: EventHandler<()>,
) -> Element {
    if !open {
        return rsx! {};
    }
    let cancel_text = if cancel_label.is_empty() {
        translate("common-cancel")
    } else {
        cancel_label
    };
    let confirm_text = if !confirm_label.is_empty() {
        confirm_label
    } else if destructive {
        translate("common-delete")
    } else {
        translate("common-confirm")
    };
    let confirm_variant = if destructive {
        ButtonVariant::Destructive
    } else {
        ButtonVariant::Primary
    };

    #[cfg(feature = "tui")]
    if use_renderer() == Renderer::Tui {
        return rsx! {
            Modal {
                id: Some("confirm-dialog".to_string()),
                backdrop: true,
                on_key: move |key: SurfaceKeyEvent| {
                    if key.code == SurfaceKeyCode::Escape {
                        on_cancel.call(());
                    } else if key.code == SurfaceKeyCode::Enter {
                        on_confirm.call(());
                    }
                },
                Text {
                    text: title,
                    tone: if destructive {
                        SemanticTone::Warning
                    } else {
                        SemanticTone::Default
                    },
                    bold: true,
                }
                if !description.is_empty() {
                    Text {
                        text: description,
                        tone: SemanticTone::Muted,
                    }
                }
                {children}
                Row {
                    gap: 1,
                    justify: SurfaceJustify::End,
                    Button {
                        id: "confirm-dialog-cancel",
                        variant: cancel_variant,
                        size: button_size,
                        on_press: move |()| on_cancel.call(()),
                        "{cancel_text}"
                    }
                    Button {
                        id: "confirm-dialog-accept",
                        variant: confirm_variant,
                        size: button_size,
                        on_press: move |()| on_confirm.call(()),
                        "{confirm_text}"
                    }
                }
            }
        };
    }

    rsx! {
        AlertDialogRoot {
            open: true,
            on_open_change: Callback::new(move |next: bool| {
                if !next {
                    on_cancel.call(());
                }
            }),
            AlertDialogContent {
                class,
                "data-vmux-confirm-dialog": "",
                "data-destructive": if destructive { "true" } else { "false" },
                div {
                    class: "flex flex-col gap-4 focus:outline-none",
                    onkeydown: move |event: KeyboardEvent| {
                        if event.key() == Key::Escape {
                            event.prevent_default();
                            event.stop_propagation();
                            on_cancel.call(());
                        } else if event.key() == Key::Enter {
                            event.prevent_default();
                            event.stop_propagation();
                            on_confirm.call(());
                        }
                    },
                    AlertDialogTitle { "{title}" }
                    if !description.is_empty() {
                        AlertDialogDescription { class: description_class, "{description}" }
                    }
                    {children}
                    AlertDialogActions { class: "flex flex-row justify-end gap-2",
                        Button {
                            size: button_size,
                            variant: cancel_variant,
                            "data-vmux-confirm-cancel": "",
                            onclick: move |_| on_cancel.call(()),
                            "{cancel_text}"
                        }
                        Button {
                            size: button_size,
                            variant: confirm_variant,
                            "data-vmux-confirm-accept": "",
                            onclick: move |_| on_confirm.call(()),
                            "{confirm_text}"
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::{Event, Mutation, VirtualDom};
    use dioxus_html::{EventData, SerializedHtmlEventConverter, SerializedMouseData};

    #[component]
    fn ClosedConfirmFixture() -> Element {
        rsx! {
            ConfirmDialog {
                open: false,
                title: "Delete workspace".to_string(),
                description: "This action cannot be undone.".to_string(),
                on_confirm: move |_| {},
                on_cancel: move |_| {},
            }
        }
    }

    #[component]
    fn DestructiveConfirmFixture() -> Element {
        let mut confirmed = use_signal(|| 0usize);
        let mut canceled = use_signal(|| 0usize);
        rsx! {
            ConfirmDialog {
                open: true,
                title: "Delete secret".to_string(),
                description: "Permanently remove API_KEY from vault?".to_string(),
                confirm_label: "Remove".to_string(),
                cancel_label: "Keep".to_string(),
                destructive: true,
                class: "max-w-[420px] p-5".to_string(),
                on_confirm: move |_| confirmed.set(confirmed() + 1),
                on_cancel: move |_| canceled.set(canceled() + 1),
            }
            div { "confirmed={confirmed} canceled={canceled}" }
        }
    }

    #[component]
    fn StandardConfirmFixture() -> Element {
        rsx! {
            ConfirmDialog {
                open: true,
                title: "Enable extension".to_string(),
                description: "Grant read access to workspace files.".to_string(),
                destructive: false,
                on_confirm: move |_| {},
                on_cancel: move |_| {},
            }
        }
    }

    #[test]
    fn closed_confirm_dialog_renders_nothing() {
        let mut dom = VirtualDom::new(ClosedConfirmFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(!html.contains("data-vmux-confirm-dialog"), "{html}");
    }

    #[test]
    fn destructive_confirm_dialog_uses_alertdialog_and_fires_confirm_and_cancel() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(DestructiveConfirmFixture);
        let rendered = dom.rebuild_to_vec();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("role=\"alertdialog\""), "{html}");
        assert!(
            html.contains("aria-modal=true") || html.contains("aria-modal=\"true\""),
            "{html}"
        );
        assert!(html.contains("bg-scrim"), "{html}");
        assert!(html.contains("bg-popover"), "{html}");
        assert!(html.contains("data-destructive=\"true\""), "{html}");
        assert!(html.contains("bg-destructive"), "{html}");
        assert!(html.contains("max-w-[420px] p-5"), "{html}");
        assert!(html.contains("Delete secret"), "{html}");
        assert!(
            html.contains("Permanently remove API_KEY from vault?"),
            "{html}"
        );
        assert!(html.contains("Remove"), "{html}");
        assert!(html.contains("Keep"), "{html}");

        let find_by_attr = |attr_name: &str| {
            rendered.edits.iter().find_map(|edit| match edit {
                Mutation::SetAttribute { name, id, .. } if *name == attr_name => Some(*id),
                _ => None,
            })
        };
        let accept_id = find_by_attr("data-vmux-confirm-accept").expect("accept button");
        let cancel_id = find_by_attr("data-vmux-confirm-cancel").expect("cancel button");
        let click = || {
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            )
        };
        dom.runtime().handle_event("click", click(), accept_id);
        dom.runtime().handle_event("click", click(), cancel_id);
        dom.render_immediate_to_vec();
        let updated = dioxus_ssr::render(&dom);
        assert!(updated.contains("confirmed=1 canceled=1"), "{updated}");
    }

    #[test]
    fn non_destructive_confirm_dialog_uses_primary_variant_and_description() {
        let mut dom = VirtualDom::new(StandardConfirmFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("role=\"alertdialog\""), "{html}");
        assert!(html.contains("data-destructive=\"false\""), "{html}");
        assert!(html.contains("vmux-primary-action"), "{html}");
        assert!(
            html.contains("Grant read access to workspace files."),
            "{html}"
        );
        assert!(html.contains(&translate("common-confirm")), "{html}");
        assert!(html.contains(&translate("common-cancel")), "{html}");
    }
}
