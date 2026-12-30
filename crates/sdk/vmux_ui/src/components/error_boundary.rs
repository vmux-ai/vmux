use crate::clipboard::Clipboard;
use crate::cn::cn;
use crate::components::button::{Button, ButtonSize, ButtonVariant};
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
#[cfg(feature = "tui")]
use crate::primitives::{Column, Text};
#[cfg(feature = "tui")]
use crate::surface::{
    Renderer, SemanticTone, SurfaceBorder, SurfaceInsets, SurfaceRole, SurfaceSize, use_renderer,
};
use crate::transport::HostEffect;
use dioxus::prelude::ErrorBoundary as DioxusErrorBoundary;
use dioxus::prelude::*;

#[component]
pub fn ErrorBoundary(
    #[props(default)] title: Option<String>,
    #[props(default)] fallback: Option<Element>,
    children: Element,
) -> Element {
    rsx! {
        DioxusErrorBoundary {
            handle_error: move |errors: ErrorContext| {
                if let Some(custom) = fallback.clone() {
                    return custom;
                }
                let heading = title
                    .clone()
                    .filter(|value| !value.trim().is_empty())
                    .unwrap_or_else(|| translate("ui-error-boundary-title"));
                let description = translate("ui-error-boundary-description");
                let retry_label = translate("ui-error-boundary-retry");
                let summary = errors
                    .error()
                    .map(|error| error.to_string())
                    .unwrap_or_default();
                let reset_errors = errors.clone();
                rsx! {
                    ErrorBoundaryFallback {
                        title: heading,
                        description,
                        summary,
                        retry_label,
                        on_retry: move |()| reset_errors.clear_errors(),
                    }
                }
            },
            {children}
        }
    }
}

#[component]
fn ErrorBoundaryFallback(
    title: String,
    description: String,
    summary: String,
    retry_label: String,
    on_retry: EventHandler<()>,
) -> Element {
    #[cfg(feature = "tui")]
    if use_renderer() == Renderer::Tui {
        return rsx! {
            Column {
                width: SurfaceSize::Fill,
                padding: SurfaceInsets::from((1, 1)),
                gap: 1,
                border: SurfaceBorder::Rounded,
                role: SurfaceRole::Surface,
                tone: SemanticTone::Destructive,
                Text {
                    text: title,
                    tone: SemanticTone::Destructive,
                    bold: true,
                }
                Text {
                    text: description,
                    tone: SemanticTone::Muted,
                }
                if !summary.is_empty() {
                    Text {
                        text: summary,
                        tone: SemanticTone::Muted,
                        dim: true,
                    }
                }
                Button {
                    variant: ButtonVariant::Secondary,
                    on_press: move |()| on_retry.call(()),
                    "{retry_label}"
                }
            }
        };
    }

    rsx! {
        div {
            role: "alert",
            aria_live: "assertive",
            "data-vmux-error-boundary": "",
            class: "flex min-h-40 w-full flex-col items-center justify-center p-4",
            div { class: "flex w-full max-w-md flex-col gap-3 rounded-xl border border-destructive-border bg-card/90 p-5 text-foreground shadow-sm backdrop-blur-md",
                div { class: "flex items-start gap-2.5",
                    span {
                        aria_hidden: "true",
                        class: "mt-0.5 flex size-6 shrink-0 items-center justify-center rounded-full bg-destructive-subtle text-destructive",
                        LineIconView {
                            icon: LineIcon::AlertCircle,
                            class: "size-3.5".to_string(),
                        }
                    }
                    div { class: "min-w-0 flex-1 space-y-1",
                        h3 { class: "m-0 text-ui-sm font-medium text-foreground", "{title}" }
                        p { class: "m-0 text-ui-xs leading-relaxed text-muted-foreground", "{description}" }
                        if !summary.is_empty() {
                            pre {
                                "data-vmux-error-summary": "",
                                class: "m-0 max-h-36 overflow-auto whitespace-pre-wrap break-words rounded-md border border-border-subtle bg-surface-subtle p-2 font-mono text-ui-xxs text-muted-foreground",
                                "{summary}"
                            }
                        }
                    }
                }
                div { class: "flex items-center justify-end gap-2",
                    Button {
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Xs,
                        "data-vmux-error-retry": "",
                        onclick: move |_| on_retry.call(()),
                        LineIconView {
                            icon: LineIcon::RefreshCw,
                            class: "size-3".to_string(),
                        }
                        "{retry_label}"
                    }
                }
            }
        }
    }
}

#[component]
pub fn ErrorBoundaryCard(
    #[props(default)] title: String,
    summary: String,
    #[props(default)] reset_label: String,
    #[props(default)] copy_label: String,
    #[props(default)] on_reset: Option<EventHandler<()>>,
    #[props(default)] on_copy: Option<EventHandler<String>>,
    #[props(default)] class: String,
) -> Element {
    let resolved_title = if title.is_empty() {
        translate("error-page-failed-load")
    } else {
        title
    };
    let resolved_reset = if reset_label.is_empty() {
        translate("layout-reload")
    } else {
        reset_label
    };
    let resolved_copy = if copy_label.is_empty() {
        translate("common-copy")
    } else {
        copy_label
    };
    let copy_payload = summary.clone();

    rsx! {
        div {
            role: "alert",
            aria_live: "assertive",
            "data-vmux-error-boundary-card": "",
            class: cn([
                "flex min-h-40 w-full flex-col items-center justify-center p-4",
                class.as_str(),
            ]),
            div { class: "flex w-full max-w-md flex-col gap-3 rounded-xl border border-destructive-border bg-card p-5 text-foreground shadow-sm",
                div { class: "flex items-start gap-2.5",
                    span {
                        aria_hidden: "true",
                        class: "mt-0.5 flex size-6 shrink-0 items-center justify-center rounded-full bg-destructive-subtle text-destructive",
                        LineIconView {
                            icon: LineIcon::AlertCircle,
                            class: "size-3.5".to_string(),
                        }
                    }
                    div { class: "min-w-0 flex-1 space-y-1",
                        h3 { class: "m-0 text-ui-sm font-medium text-foreground", "{resolved_title}" }
                        if !summary.is_empty() {
                            pre {
                                "data-vmux-error-summary": "",
                                class: "m-0 max-h-36 overflow-auto whitespace-pre-wrap break-words rounded-md border border-border-subtle bg-surface-subtle p-2 font-mono text-ui-xxs text-muted-foreground",
                                "{summary}"
                            }
                        }
                    }
                }
                div { class: "flex items-center justify-end gap-2",
                    if !copy_payload.is_empty() || on_copy.is_some() {
                        Button {
                            variant: ButtonVariant::Ghost,
                            size: ButtonSize::Xs,
                            "data-vmux-error-copy": "",
                            onclick: move |_| {
                                let _ = bool::from(HostEffect::from(Clipboard(&copy_payload)));
                                if let Some(handler) = on_copy {
                                    handler.call(copy_payload.clone());
                                }
                            },
                            LineIconView {
                                icon: LineIcon::Copy,
                                class: "size-3".to_string(),
                            }
                            "{resolved_copy}"
                        }
                    }
                    if let Some(handler) = on_reset {
                        Button {
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Xs,
                            "data-vmux-error-reset": "",
                            onclick: move |_| handler.call(()),
                            LineIconView {
                                icon: LineIcon::RefreshCw,
                                class: "size-3".to_string(),
                            }
                            "{resolved_reset}"
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn PaneErrorBoundary(
    #[props(default)] title: String,
    #[props(default)] reset_label: String,
    #[props(default)] copy_label: String,
    #[props(default)] on_reset: Option<EventHandler<()>>,
    #[props(default)] on_copy: Option<EventHandler<String>>,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    rsx! {
        DioxusErrorBoundary {
            handle_error: move |errors: ErrorContext| {
                let summary = errors
                    .error()
                    .map(|error| error.to_string())
                    .unwrap_or_default();
                let reset_errors = errors.clone();
                rsx! {
                    ErrorBoundaryCard {
                        title: title.clone(),
                        summary,
                        reset_label: reset_label.clone(),
                        copy_label: copy_label.clone(),
                        class: class.clone(),
                        on_copy,
                        on_reset: move |()| {
                            reset_errors.clear_errors();
                            if let Some(handler) = on_reset {
                                handler.call(());
                            }
                        },
                    }
                }
            },
            {children}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::{Event, Mutation, VirtualDom};
    use dioxus_html::{EventData, SerializedHtmlEventConverter, SerializedMouseData};

    #[component]
    fn FaultyPane(should_fail: ReadSignal<bool>) -> Element {
        if should_fail() {
            let _ = "not-a-number".parse::<usize>()?;
        }
        rsx! {
            div { "data-vmux-recovered-pane": "", "Healthy pane" }
        }
    }

    #[component]
    fn BoundaryFixture() -> Element {
        let mut fail = use_signal(|| true);
        let mut copied = use_signal(String::new);
        let mut resets = use_signal(|| 0usize);
        rsx! {
            PaneErrorBoundary {
                title: "Inspector crashed".to_string(),
                on_copy: move |text| copied.set(text),
                on_reset: move |_| {
                    fail.set(false);
                    resets.set(resets() + 1);
                },
                FaultyPane { should_fail: fail }
            }
            div { "resets={resets} copied={copied}" }
        }
    }

    #[test]
    fn pane_error_boundary_catches_child_error_copies_summary_and_recovers_on_reload() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(BoundaryFixture);
        dom.rebuild_in_place();
        let rendered = dom.render_immediate_to_vec();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("data-vmux-error-boundary-card"), "{html}");
        assert!(html.contains("role=\"alert\""), "{html}");
        assert!(html.contains("Inspector crashed"), "{html}");
        assert!(html.contains("invalid digit"), "{html}");
        assert!(!html.contains("Healthy pane"), "{html}");

        let find_btn = |attr_name: &str| {
            rendered.edits.iter().find_map(|edit| match edit {
                Mutation::SetAttribute { name, id, .. } if *name == attr_name => Some(*id),
                _ => None,
            })
        };
        let copy_btn = find_btn("data-vmux-error-copy").expect("copy error button");
        let reset_btn = find_btn("data-vmux-error-reset").expect("reload button");
        let click = || {
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            )
        };
        dom.runtime().handle_event("click", click(), copy_btn);
        dom.render_immediate_to_vec();
        let after_copy = dioxus_ssr::render(&dom);
        assert!(after_copy.contains("copied=invalid digit"), "{after_copy}");

        dom.runtime().handle_event("click", click(), reset_btn);
        dom.render_immediate_to_vec();
        let recovered = dioxus_ssr::render(&dom);
        assert!(recovered.contains("Healthy pane"), "{recovered}");
        assert!(recovered.contains("resets=1"), "{recovered}");
        assert!(
            !recovered.contains("data-vmux-error-boundary-card"),
            "{recovered}"
        );
    }
}
