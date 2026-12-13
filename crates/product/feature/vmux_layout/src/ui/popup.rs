use dioxus::prelude::*;
use vmux_ui::hooks::{send, use_versioned_effect_from_current};

use super::extension::ToolbarAnchor;
use super::state::LayoutUi;
use crate::event::{LayoutOverlayEvent, LayoutOverlayKind};

#[component]
pub(super) fn PopupLayer(
    #[props(default)] label: String,
    on_close: EventHandler<()>,
    #[props(default)] on_resize: Option<EventHandler<()>>,
    children: Element,
) -> Element {
    rsx! {
        div {
            class: "pointer-events-auto fixed inset-0 z-[1000]",
            role: (!label.is_empty()).then_some("dialog"),
            aria_label: (!label.is_empty()).then_some(label.clone()),
            tabindex: "-1",
            onmounted: move |event: MountedEvent| { let node = event.data(); spawn(async move { let _ = node.set_focus(true).await; }); },
            onkeydown: move |event| { if event.key() == Key::Escape { event.prevent_default(); on_close.call(()); } },
            onpointerdown: move |_| on_close.call(()),
            onresize: move |_: ResizeEvent| { if let Some(handler) = on_resize { handler.call(()); } },
            {children}
        }
    }
}

#[component]
pub(super) fn ToolbarPopupPanel(
    overlay_id: String,
    #[props(default)] label: String,
    #[props(default = 360.0)] width: f32,
    #[props(default = 600.0)] max_height: f32,
    #[props(default)] fixed_height: bool,
    on_close: EventHandler<()>,
    #[props(default)] on_resize: Option<EventHandler<()>>,
    children: Element,
) -> Element {
    let toolbar = use_context::<ToolbarAnchor>();
    let dismiss_revision = LayoutUi::current().use_selector(|state| state.overlay_dismiss_revision);
    use_versioned_effect_from_current(
        *dismiss_revision.peek(),
        move || Some((dismiss_revision(), ())),
        move |()| on_close.call(()),
    );
    use_effect(move || {
        spawn(async move {
            if toolbar.refresh_placement().await.is_some()
                && let Some(handler) = on_resize
            {
                handler.call(());
            }
        });
    });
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
    let placement = toolbar.placement();
    let panel_style = if fixed_height {
        placement.style(width, max_height)
    } else {
        placement.max_height_style(width, max_height)
    };
    rsx! {
        PopupLayer {
            label,
            on_close,
            on_resize: Some(EventHandler::new(move |_| {
                if let Some(handler) = on_resize {
                    handler.call(());
                }
                spawn(async move {
                    let _ = toolbar.refresh_placement().await;
                });
            })),
            div {
                class: "absolute flex flex-col overflow-hidden rounded-[14px] bg-popover text-foreground shadow-[0_18px_48px_rgba(0,0,0,0.42)] ring-1 ring-foreground/12",
                style: "{panel_style}",
                onpointerdown: move |event| event.stop_propagation(),
                {children}
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct PopupPlacement {
    pub(super) right: i32,
    pub(super) top: i32,
}

impl PopupPlacement {
    pub(super) fn new(right: i32, bottom: i32) -> Self {
        Self {
            right: right.max(48),
            top: bottom.max(40) + 8,
        }
    }

    pub(super) fn style(self, width: f32, height: f32) -> String {
        format!(
            "right:max(8px,calc(100vw - {}px));top:{}px;width:min({:.0}px,calc(100vw - 16px));height:min({:.0}px,calc(100vh - {}px));",
            self.right,
            self.top,
            width.clamp(200.0, 360.0),
            height.max(80.0),
            self.top + 8
        )
    }

    pub(super) fn max_height_style(self, width: f32, max_height: f32) -> String {
        format!(
            "right:max(8px,calc(100vw - {}px));top:{}px;width:min({:.0}px,calc(100vw - 16px));max-height:min({:.0}px,calc(100vh - {}px));",
            self.right,
            self.top,
            width.clamp(200.0, 360.0),
            max_height.max(80.0),
            self.top + 8
        )
    }
}
