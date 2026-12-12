use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;

#[component]
pub fn ColumnResizeHandle(
    #[props(default)] active: bool,
    #[props(default = "group absolute inset-y-0 right-0 z-30 flex w-1.5 cursor-col-resize items-center justify-center".to_string())]
    class: String,
    #[props(default)] style: String,
    #[props(default = "pointer-events-none h-9 w-1 rounded-full bg-surface-selected opacity-0 transition-opacity group-hover:opacity-100".to_string())]
    indicator_class: String,
    #[props(default)] active_indicator_class: String,
    on_start: EventHandler<f64>,
) -> Element {
    let pill_class = if active && !active_indicator_class.is_empty() {
        active_indicator_class
    } else {
        indicator_class
    };
    rsx! {
        div {
            class,
            style: (!style.is_empty()).then_some(style),
            onpointerdown: move |event: PointerEvent| {
                if event.trigger_button() != Some(MouseButton::Primary) {
                    return;
                }
                event.prevent_default();
                on_start.call(event.client_coordinates().x);
            },
            span { class: pill_class }
        }
    }
}

#[component]
pub fn ResizeDragOverlay(
    origin_x: f64,
    origin_width: f64,
    min_width: f64,
    max_width: f64,
    #[props(default)] absolute_x: bool,
    #[props(default)] offset_x: f64,
    on_resize: EventHandler<f64>,
    on_commit: EventHandler<f64>,
    #[props(default)] on_cancel: Option<EventHandler<()>>,
) -> Element {
    let mut latest = use_signal(|| origin_width.clamp(min_width, max_width));
    let compute = move |client_x: f64| {
        let raw = if absolute_x {
            client_x - offset_x
        } else {
            origin_width + client_x - origin_x
        };
        raw.clamp(min_width, max_width)
    };
    rsx! {
        div {
            class: "pointer-events-auto fixed inset-0 z-[900] cursor-col-resize select-none touch-none",
            onpointermove: move |event: PointerEvent| {
                if !event.held_buttons().contains(MouseButton::Primary) {
                    if let Some(cancel) = on_cancel {
                        cancel.call(());
                    } else {
                        on_commit.call(latest());
                    }
                    return;
                }
                let width = compute(event.client_coordinates().x);
                latest.set(width);
                on_resize.call(width);
            },
            onpointerup: move |event: PointerEvent| {
                let width = compute(event.client_coordinates().x);
                latest.set(width);
                on_commit.call(width);
            },
            onpointercancel: move |_| {
                if let Some(cancel) = on_cancel {
                    cancel.call(());
                } else {
                    on_commit.call(latest());
                }
            },
        }
    }
}
