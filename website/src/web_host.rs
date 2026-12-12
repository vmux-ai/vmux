#[cfg(target_arch = "wasm32")]
use std::cell::RefCell;
#[cfg(target_arch = "wasm32")]
use std::rc::Rc;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::closure::Closure;

use vmux_ui::transport::event_listener::EventListenerError;
use vmux_ui::transport::{BytesListener, DismissAnswer, PageHost};

#[cfg(target_arch = "wasm32")]
struct ToggleListenerGuard {
    el: web_sys::Element,
    cb: Rc<RefCell<Option<Closure<dyn FnMut(web_sys::Event)>>>>,
}

#[cfg(target_arch = "wasm32")]
impl Drop for ToggleListenerGuard {
    fn drop(&mut self) {
        if let Some(cb) = self.cb.borrow_mut().take() {
            let _ = self
                .el
                .remove_event_listener_with_callback("toggle", cb.as_ref().unchecked_ref());
        }
    }
}

pub struct WebPageHost;

impl PageHost for WebPageHost {
    fn send(&self, _id: &str, _bytes: &[u8]) -> Result<(), EventListenerError> {
        Ok(())
    }

    fn listen(&self, _id: &str, _on_bytes: BytesListener) -> Result<(), EventListenerError> {
        Ok(())
    }

    fn focus_element(&self, element_id: &str) {
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(el) = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id(element_id))
                .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
            {
                let _ = el.focus();
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = element_id;
    }

    fn show_dropdown_popover(&self, element_id: &str) {
        #[cfg(target_arch = "wasm32")]
        {
            let Some(window) = web_sys::window() else {
                return;
            };
            let Some(doc) = window.document() else {
                return;
            };
            let Some(el) = doc.get_element_by_id(element_id) else {
                return;
            };
            let Ok(html) = el.clone().dyn_into::<web_sys::HtmlElement>() else {
                return;
            };
            if let Ok(method) = js_sys::Reflect::get(&html, &"showPopover".into())
                && let Ok(func) = method.dyn_into::<js_sys::Function>()
            {
                let _ = func.call0(&html);
            }
            let _ = el.class_list().remove_1("invisible");
            if let Some(parent) = el.parent_element()
                && let Ok(Some(trigger)) = parent.query_selector("[data-vmux-dropdown-trigger]")
            {
                let rect = trigger.get_bounding_client_rect();
                let popup_rect = html.get_bounding_client_rect();
                let vw = window
                    .inner_width()
                    .ok()
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1280.0);
                let vh = window
                    .inner_height()
                    .ok()
                    .and_then(|v| v.as_f64())
                    .unwrap_or(800.0);
                let align_end = el.get_attribute("data-vmux-popup-align").as_deref() == Some("end");
                let raw_left = if align_end {
                    rect.right() - popup_rect.width()
                } else {
                    rect.left()
                };
                let max_left = (vw - popup_rect.width() - 8.0).max(8.0);
                let left = raw_left.clamp(8.0, max_left);
                let below_top = rect.bottom() + 6.0;
                let top = if below_top + popup_rect.height() > vh - 8.0
                    && rect.top() - 6.0 - popup_rect.height() >= 8.0
                {
                    rect.top() - 6.0 - popup_rect.height()
                } else {
                    below_top
                };
                let style = html.style();
                let _ = style.set_property("left", &format!("{:.1}px", left));
                let _ = style.set_property("top", &format!("{:.1}px", top));
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = element_id;
    }

    fn watch_dropdown_dismiss(&self, popup_id: &str, _activation: u64) -> DismissAnswer {
        #[cfg(target_arch = "wasm32")]
        {
            let popup_id = popup_id.to_string();
            Box::pin(async move {
                let Some(el) = web_sys::window()
                    .and_then(|w| w.document())
                    .and_then(|d| d.get_element_by_id(&popup_id))
                else {
                    return false;
                };
                let holder: Rc<RefCell<Option<Closure<dyn FnMut(web_sys::Event)>>>> =
                    Rc::new(RefCell::new(None));
                let _guard = ToggleListenerGuard {
                    el: el.clone(),
                    cb: Rc::clone(&holder),
                };
                let promise = js_sys::Promise::new(&mut |resolve, _| {
                    let listener_el = el.clone();
                    let holder_cb = Rc::clone(&holder);
                    let cb =
                        Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
                            let closed = js_sys::Reflect::get(&event, &"newState".into())
                                .ok()
                                .and_then(|v| v.as_string())
                                .as_deref()
                                == Some("closed");
                            if closed {
                                if let Some(c) = holder_cb.borrow_mut().take() {
                                    let _ = listener_el.remove_event_listener_with_callback(
                                        "toggle",
                                        c.as_ref().unchecked_ref(),
                                    );
                                }
                                let _ = resolve.call1(&wasm_bindgen::JsValue::NULL, &true.into());
                            }
                        });
                    let _ =
                        el.add_event_listener_with_callback("toggle", cb.as_ref().unchecked_ref());
                    *holder.borrow_mut() = Some(cb);
                });
                wasm_bindgen_futures::JsFuture::from(promise)
                    .await
                    .ok()
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
            })
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (popup_id, _activation);
            Box::pin(std::future::ready(false))
        }
    }

    fn scroll_element_into_view(&self, element_id: &str) {
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(el) = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id(element_id))
            {
                el.scroll_into_view();
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = element_id;
    }

    fn scroll_element_into_view_vertical(&self, element_id: &str) {
        self.scroll_element_into_view(element_id);
    }

    fn scroll_element_to(&self, element_id: &str, top: f64) {
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(el) = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id(element_id))
            {
                el.set_scroll_top(top.max(0.0) as i32);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (element_id, top);
    }

    fn select_element_text(&self, element_id: &str) {
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(input) = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id(element_id))
                .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
            {
                input.select();
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = element_id;
    }
}
