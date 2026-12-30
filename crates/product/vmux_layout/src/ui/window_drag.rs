#![allow(non_snake_case)]

use std::rc::Rc;

use dioxus::prelude::*;
use vmux_ui::hooks::send;

use crate::event::WindowDragRegionEvent;

#[component]
pub(crate) fn WindowDragRegion(
    #[props(into)] id: String,
    revision: String,
    #[props(default)] blocked: bool,
    class: &'static str,
    style: &'static str,
) -> Element {
    let mut region = use_signal(|| None::<Rc<MountedData>>);
    let drop_id = id.clone();
    use_drop(move || {
        let _ = send(&WindowDragRegionEvent {
            id: drop_id,
            removed: true,
            ..Default::default()
        });
    });
    let publish = move || {
        let id = id.clone();
        spawn(async move {
            let Some(region) = region() else {
                return;
            };
            let Ok(rect) = region.get_client_rect().await else {
                return;
            };
            let _ = send(&WindowDragRegionEvent {
                id,
                removed: false,
                blocked,
                left: rect.origin.x as f32,
                top: rect.origin.y as f32,
                width: rect.size.width as f32,
                height: rect.size.height as f32,
            });
        });
    };
    let publish_revised = publish.clone();
    use_effect(use_reactive!(|revision| {
        let _ = revision;
        publish_revised();
    }));
    let publish_mounted = publish.clone();

    rsx! {
        div {
            class,
            style,
            onmounted: move |event: Event<MountedData>| {
                region.set(Some(event.data()));
                publish_mounted();
            },
            onresize: move |_: Event<ResizeData>| publish(),
        }
    }
}
