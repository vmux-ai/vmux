use dioxus::prelude::*;

pub fn use_is_mac() -> bool {
    use_hook(|| {
        #[cfg(target_arch = "wasm32")]
        {
            wasm::detect_is_mac()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            false
        }
    })
}

pub fn use_clipboard_copy() -> Callback<String> {
    use_callback(|_text: String| {
        #[cfg(target_arch = "wasm32")]
        wasm::copy(_text);
    })
}

pub fn use_copy_link() -> Callback<String> {
    use_callback(|_id: String| {
        #[cfg(target_arch = "wasm32")]
        wasm::copy_link(_id);
    })
}

pub fn use_dmg_download() -> Callback<()> {
    use_callback(|()| {
        #[cfg(target_arch = "wasm32")]
        wasm::download();
    })
}

pub fn schedule_after_ms(ms: i32, callback: impl FnOnce() + 'static) {
    #[cfg(target_arch = "wasm32")]
    wasm::schedule_after_ms(ms, callback);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (ms, callback);
    }
}

pub fn use_scroll_parallax() {
    use_effect(move || {
        #[cfg(target_arch = "wasm32")]
        wasm::attach_scroll_parallax();
    });
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use std::cell::Cell;
    use std::collections::HashMap;
    use std::rc::Rc;

    use dioxus::prelude::spawn;
    use serde::Deserialize;
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen_futures::JsFuture;
    use web_sys::HtmlAnchorElement;

    #[derive(Deserialize)]
    struct Updates {
        downloads: Option<HashMap<String, DownloadEntry>>,
    }

    #[derive(Deserialize)]
    struct DownloadEntry {
        url: String,
    }

    const PLATFORM_KEY: &str = "macos-aarch64";

    pub fn detect_is_mac() -> bool {
        let Some(window) = web_sys::window() else {
            return false;
        };
        let nav = window.navigator();
        if let Ok(ua) = nav.user_agent()
            && ua.contains("Mac")
        {
            return true;
        }
        if let Ok(platform) = nav.platform()
            && platform.contains("Mac")
        {
            return true;
        }
        false
    }

    pub fn copy(text: String) {
        spawn(async move {
            if let Some(window) = web_sys::window() {
                let _ = JsFuture::from(window.navigator().clipboard().write_text(&text)).await;
            }
        });
    }

    pub fn copy_link(id: String) {
        spawn(async move {
            if let Some(window) = web_sys::window() {
                let loc = window.location();
                let origin = loc.origin().unwrap_or_default();
                let path = loc.pathname().unwrap_or_default();
                let url = format!("{origin}{path}#{id}");
                let _ = JsFuture::from(window.navigator().clipboard().write_text(&url)).await;
            }
        });
    }

    pub fn download() {
        spawn(async move {
            let _ = trigger_download().await;
        });
    }

    pub fn schedule_after_ms(ms: i32, callback: impl FnOnce() + 'static) {
        let Some(window) = web_sys::window() else {
            return;
        };
        let closure = Closure::once_into_js(callback);
        let _ = window
            .set_timeout_with_callback_and_timeout_and_arguments_0(closure.unchecked_ref(), ms);
    }

    pub fn attach_scroll_parallax() {
        thread_local! {
            static ATTACHED: Cell<bool> = const { Cell::new(false) };
        }

        let Some(window) = web_sys::window() else {
            return;
        };

        let update = Rc::new(move || {
            let Some(window) = web_sys::window() else {
                return;
            };
            let Some(document) = window.document() else {
                return;
            };
            let viewport_height = window
                .inner_height()
                .ok()
                .and_then(|value| value.as_f64())
                .unwrap_or(900.0);
            let viewport_center = viewport_height * 0.5;

            if let Ok(nodes) = document.query_selector_all("[data-parallax]") {
                for index in 0..nodes.length() {
                    let Some(element) = nodes
                        .item(index)
                        .and_then(|node| node.dyn_into::<web_sys::Element>().ok())
                    else {
                        continue;
                    };
                    let speed = element
                        .get_attribute("data-parallax")
                        .and_then(|raw| raw.parse::<f64>().ok())
                        .unwrap_or(0.0);
                    let rect = element.get_bounding_client_rect();
                    let center = rect.top() + rect.height() * 0.5;
                    let delta = ((center - viewport_center) * speed).clamp(-44.0, 44.0);
                    let _ = element.set_attribute("style", &format!("--parallax-y:{delta:.1}px"));
                }
            }

            if let Ok(nodes) = document.query_selector_all("[data-reveal]") {
                let threshold = viewport_height * 0.92;
                for index in 0..nodes.length() {
                    let Some(element) = nodes
                        .item(index)
                        .and_then(|node| node.dyn_into::<web_sys::Element>().ok())
                    else {
                        continue;
                    };
                    let rect = element.get_bounding_client_rect();
                    if rect.top() <= threshold {
                        let _ = element.set_attribute("data-visible", "true");
                    }
                }
            }
        });

        update();

        if let Some(document) = window.document()
            && let Some(root) = document.document_element()
        {
            let _ = root.set_attribute("data-reveal-ready", "true");
        }

        if ATTACHED.with(Cell::get) {
            return;
        }
        ATTACHED.with(|attached| attached.set(true));

        let scheduled = Rc::new(Cell::new(false));
        let trigger = {
            let scheduled = scheduled.clone();
            let update = update.clone();
            let window = window.clone();
            Closure::<dyn FnMut()>::new(move || {
                if scheduled.get() {
                    return;
                }
                scheduled.set(true);
                let scheduled_inner = scheduled.clone();
                let update_inner = update.clone();
                let frame = Closure::once_into_js(move || {
                    scheduled_inner.set(false);
                    update_inner();
                });
                let _ = window.request_animation_frame(frame.unchecked_ref());
            })
        };

        let _ = window.add_event_listener_with_callback("scroll", trigger.as_ref().unchecked_ref());
        let _ = window.add_event_listener_with_callback("resize", trigger.as_ref().unchecked_ref());
        trigger.forget();
    }

    async fn trigger_download() -> Result<(), String> {
        let response = gloo_net::http::Request::get("/updates.json")
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let updates: Updates = response.json().await.map_err(|e| e.to_string())?;
        let url = updates
            .downloads
            .as_ref()
            .and_then(|d| d.get(PLATFORM_KEY))
            .map(|d| d.url.clone())
            .ok_or("no download url for platform")?;

        let window = web_sys::window().ok_or("no window")?;
        let document = window.document().ok_or("no document")?;
        let body = document.body().ok_or("no body")?;
        let anchor: HtmlAnchorElement = document
            .create_element("a")
            .map_err(|_| "create_element failed")?
            .dyn_into()
            .map_err(|_| "not an anchor")?;
        anchor.set_href(&url);
        anchor.set_target("_blank");
        anchor.set_rel("noopener");
        body.append_child(&anchor).map_err(|_| "append failed")?;
        anchor.click();
        body.remove_child(&anchor).map_err(|_| "remove failed")?;
        Ok(())
    }
}
