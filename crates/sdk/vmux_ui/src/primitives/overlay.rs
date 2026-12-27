use dioxus::prelude::*;

use crate::cn::cn;
#[cfg(feature = "tui")]
use crate::surface::{
    Renderer, SurfaceElement, SurfaceInsets, SurfaceKind, SurfaceListener, SurfaceListeners,
    SurfaceNodeSpec, SurfaceRole, SurfaceStyle, use_renderer,
};
use crate::surface::{SurfaceBorder, SurfaceKeyEvent, SurfaceSize};

use super::html_classes::BorderClass;

#[component]
pub fn SurfaceModal(
    #[props(default)] id: Option<String>,
    #[props(default = true)] backdrop: bool,
    #[props(default = SurfaceSize::Percent(60.0))] width: SurfaceSize,
    #[props(default)] height: SurfaceSize,
    #[props(default = SurfaceBorder::Rounded)] border: SurfaceBorder,
    #[props(default = 100)] z_index: i32,
    #[props(default)] class: String,
    #[props(default)] on_key: Option<EventHandler<SurfaceKeyEvent>>,
    #[props(default)] children: Element,
) -> Element {
    #[cfg(feature = "tui")]
    if use_renderer() == Renderer::Tui {
        let style = SurfaceStyle {
            width,
            height,
            border,
            padding: SurfaceInsets::from((1, 0)),
            role: SurfaceRole::Modal,
            z_index,
            ..SurfaceStyle::default()
        };
        let listeners = SurfaceListeners {
            on_key: on_key.map(|handler| SurfaceListener::from(handler).0),
            ..SurfaceListeners::default()
        };
        return Ok(VNode::from(SurfaceElement {
            spec: SurfaceNodeSpec {
                kind: SurfaceKind::Modal { backdrop },
                id,
                focusable: true,
                style,
            },
            listeners,
            children: Some(children),
        }));
    }
    let _ = (width, height, z_index);
    let border_class: &'static str = BorderClass(border).into();
    let wrapper_class = if backdrop {
        "fixed inset-0 z-50 flex items-center justify-center bg-black/50"
    } else {
        "fixed inset-0 z-50 flex items-center justify-center pointer-events-none"
    };
    let panel_class = cn([
        "pointer-events-auto flex flex-col gap-2 rounded-lg bg-popover p-4 text-popover-foreground shadow-lg",
        border_class,
        &class,
    ]);
    rsx! {
        div {
            class: "{wrapper_class}",
            div {
                id,
                role: "dialog",
                aria_modal: "true",
                tabindex: "0",
                class: "{panel_class}",
                onkeydown: move |event: KeyboardEvent| {
                    if let Some(handler) = &on_key {
                        handler.call(SurfaceKeyEvent::from(event.data().as_ref()));
                    }
                },
                {children}
            }
        }
    }
}
