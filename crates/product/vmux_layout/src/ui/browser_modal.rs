use super::popup::ToolbarPopupPanel;
use dioxus::prelude::*;
use std::rc::Rc;
use vmux_api::browser::{BrowserModalBoundsRequest, BrowserModalCloseRequest, BrowserModalState};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

#[component]
pub(super) fn BrowserModal(popup: BrowserModalState) -> Element {
    let id = popup.id.clone();
    let mut node = use_signal(|| None::<Rc<MountedData>>);
    let publish_id = id.clone();
    let publish = move || {
        let id = publish_id.clone();
        spawn(async move {
            let Some(node) = node.peek().clone() else {
                return;
            };
            let Ok(rect) = node.get_client_rect().await else {
                return;
            };
            let _ = send(&BrowserModalBoundsRequest {
                id,
                left: rect.origin.x as f32,
                top: rect.origin.y as f32,
                width: rect.size.width as f32,
                height: rect.size.height as f32,
            });
        });
    };
    let publish_viewport = publish.clone();
    let publish_mounted = publish.clone();
    let dismiss_id = id.clone();
    let close_id = id.clone();
    let overlay_id = format!("browser-modal-{id}");
    use_drop(move || {
        let _ = send(&BrowserModalCloseRequest { id });
    });
    rsx! {
        ToolbarPopupPanel {
            overlay_id,
            label: popup.title.clone(),
            fixed_height: true,
            on_close: move |_| {
                let _ = send(&BrowserModalCloseRequest { id: dismiss_id.clone() });
            },
            on_resize: Some(EventHandler::new(move |_| publish_viewport())),
            header { class: "flex h-10 shrink-0 items-center gap-2 border-b border-border/60 px-3",
                if let Some(icon) = popup.icon { img { src: icon, alt: "", class: "size-5 shrink-0 object-contain" } }
                div { class: "min-w-0 flex-1",
                    p { class: "truncate text-xs font-semibold text-foreground", "{popup.title}" }
                    p { class: "truncate font-mono text-[10px] text-muted-foreground", "{popup.origin}" }
                }
                button { r#type: "button", aria_label: translate("common-close"), class: "flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-foreground/[0.08] hover:text-foreground", onclick: move |_| {
                    let _ = send(&BrowserModalCloseRequest { id: close_id.clone() });
                },
                    LineIconView { icon: LineIcon::X, class: "size-3.5".to_string() }
                }
            }
            div {
                class: "pointer-events-none min-h-0 w-full flex-1",
                onmounted: move |event: MountedEvent| {
                    node.set(Some(event.data()));
                    publish_mounted();
                },
                onresize: move |_: ResizeEvent| publish(),
            }
        }
    }
}
