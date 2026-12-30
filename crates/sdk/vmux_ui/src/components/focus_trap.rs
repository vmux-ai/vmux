#[cfg(feature = "tui")]
use crate::primitives::{Modal, View};
#[cfg(feature = "tui")]
use crate::surface::{Renderer, SurfaceBorder, SurfaceKeyCode, SurfaceKeyEvent, use_renderer};
use crate::transport::{HostBinding, HostEffect};
use dioxus::core::current_scope_id;
use dioxus::prelude::*;

#[component]
pub fn FocusTrap(
    #[props(default = true)] active: bool,
    #[props(default)] label: Option<String>,
    #[props(default)] on_escape: Option<EventHandler<()>>,
    children: Element,
) -> Element {
    #[cfg(feature = "tui")]
    if use_renderer() == Renderer::Tui {
        if active {
            return rsx! {
                Modal {
                    backdrop: false,
                    border: SurfaceBorder::None,
                    on_key: move |event: SurfaceKeyEvent| {
                        if event.code == SurfaceKeyCode::Escape
                            && let Some(handler) = on_escape
                        {
                            handler.call(());
                        }
                    },
                    {children}
                }
            };
        }
        return rsx! {
            View {
                {children}
            }
        };
    }

    let scope_id = use_hook(|| current_scope_id().0);
    let container_id = format!("vmux-focus-trap-{scope_id}");
    let start_focus_id = container_id.clone();
    let end_focus_id = container_id.clone();
    let mount_focus_id = container_id.clone();
    let trap_state = if active { "active" } else { "inactive" };

    rsx! {
        div {
            id: "{container_id}",
            role: "dialog",
            aria_modal: active.then_some("true"),
            aria_label: label.as_deref(),
            tabindex: "-1",
            "data-focus-trap": trap_state,
            class: "focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45",
            onmounted: move |_| {
                if active {
                    HostBinding::emit_effect(HostEffect::Focus {
                        element: mount_focus_id.clone(),
                    });
                }
            },
            onkeydown: move |event: KeyboardEvent| {
                if active
                    && event.key() == Key::Escape
                    && let Some(handler) = on_escape
                {
                    event.prevent_default();
                    event.stop_propagation();
                    handler.call(());
                }
            },
            if active {
                span {
                    tabindex: "0",
                    aria_hidden: "true",
                    "data-focus-trap-sentinel": "start",
                    class: "sr-only",
                    onfocus: move |_| {
                        HostBinding::emit_effect(HostEffect::Focus {
                            element: start_focus_id.clone(),
                        });
                    },
                }
            }
            {children}
            if active {
                span {
                    tabindex: "0",
                    aria_hidden: "true",
                    "data-focus-trap-sentinel": "end",
                    class: "sr-only",
                    onfocus: move |_| {
                        HostBinding::emit_effect(HostEffect::Focus {
                            element: end_focus_id.clone(),
                        });
                    },
                }
            }
        }
    }
}
