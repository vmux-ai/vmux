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

#[cfg(target_arch = "wasm32")]
struct OutsideDismissGuard {
    doc: web_sys::Document,
    pointer_cb: Rc<RefCell<Option<Closure<dyn FnMut(web_sys::Event)>>>>,
    key_cb: Rc<RefCell<Option<Closure<dyn FnMut(web_sys::KeyboardEvent)>>>>,
}

#[cfg(target_arch = "wasm32")]
impl OutsideDismissGuard {
    fn detach(
        doc: &web_sys::Document,
        pointer_cb: &Rc<RefCell<Option<Closure<dyn FnMut(web_sys::Event)>>>>,
        key_cb: &Rc<RefCell<Option<Closure<dyn FnMut(web_sys::KeyboardEvent)>>>>,
    ) {
        if let Some(cb) = pointer_cb.borrow_mut().take() {
            let _ = doc.remove_event_listener_with_callback_and_bool(
                "pointerdown",
                cb.as_ref().unchecked_ref(),
                true,
            );
        }
        if let Some(cb) = key_cb.borrow_mut().take() {
            let _ = doc.remove_event_listener_with_callback_and_bool(
                "keydown",
                cb.as_ref().unchecked_ref(),
                true,
            );
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for OutsideDismissGuard {
    fn drop(&mut self) {
        Self::detach(&self.doc, &self.pointer_cb, &self.key_cb);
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

    fn run_script(&self, script: String) {
        #[cfg(target_arch = "wasm32")]
        {
            let func = js_sys::Function::new_no_args(&script);
            let _ = func.call0(&wasm_bindgen::JsValue::NULL);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = script;
    }

    fn show_element_popover(&self, element_id: &str) {
        #[cfg(target_arch = "wasm32")]
        {
            let Some(el) = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id(element_id))
                .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
            else {
                return;
            };
            if let Ok(method) = js_sys::Reflect::get(&el, &"showPopover".into())
                && let Ok(func) = method.dyn_into::<js_sys::Function>()
            {
                let _ = func.call0(&el);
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
            if let Some(parent) = el.parent_element() {
                let trigger = parent
                    .query_selector("[data-vmux-dropdown-trigger]")
                    .ok()
                    .flatten()
                    .unwrap_or(parent);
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

    fn write_to_clipboard(&self, text: &str) {
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(window) = web_sys::window() {
                let clipboard = window.navigator().clipboard();
                let _ = clipboard.write_text(text);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = text;
    }

    fn watch_outside_dismiss(&self, root_id: &str, open_attr: Option<&str>) -> DismissAnswer {
        #[cfg(target_arch = "wasm32")]
        {
            let root_id = root_id.to_string();
            let _ = open_attr;
            Box::pin(async move {
                let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
                    return false;
                };
                let pointer_cb: Rc<RefCell<Option<Closure<dyn FnMut(web_sys::Event)>>>> =
                    Rc::new(RefCell::new(None));
                let key_cb: Rc<RefCell<Option<Closure<dyn FnMut(web_sys::KeyboardEvent)>>>> =
                    Rc::new(RefCell::new(None));
                let _guard = OutsideDismissGuard {
                    doc: doc.clone(),
                    pointer_cb: Rc::clone(&pointer_cb),
                    key_cb: Rc::clone(&key_cb),
                };
                let promise = js_sys::Promise::new(&mut |resolve, _| {
                    let resolve_ptr = resolve.clone();
                    let doc_ptr = doc.clone();
                    let root_ptr = root_id.clone();
                    let ptr_holder = Rc::clone(&pointer_cb);
                    let key_holder = Rc::clone(&key_cb);
                    let on_pointer =
                        Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
                            let inside = event
                                .target()
                                .and_then(|t| t.dyn_into::<web_sys::Node>().ok())
                                .zip(doc_ptr.get_element_by_id(&root_ptr))
                                .is_some_and(|(node, root)| root.contains(Some(&node)));
                            if !inside {
                                OutsideDismissGuard::detach(&doc_ptr, &ptr_holder, &key_holder);
                                let _ =
                                    resolve_ptr.call1(&wasm_bindgen::JsValue::NULL, &true.into());
                            }
                        });
                    let doc_key = doc.clone();
                    let ptr_holder_k = Rc::clone(&pointer_cb);
                    let key_holder_k = Rc::clone(&key_cb);
                    let on_key = Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(
                        move |event: web_sys::KeyboardEvent| {
                            if event.key() == "Escape" {
                                OutsideDismissGuard::detach(&doc_key, &ptr_holder_k, &key_holder_k);
                                let _ = resolve.call1(&wasm_bindgen::JsValue::NULL, &true.into());
                            }
                        },
                    );
                    let _ = doc.add_event_listener_with_callback_and_bool(
                        "pointerdown",
                        on_pointer.as_ref().unchecked_ref(),
                        true,
                    );
                    let _ = doc.add_event_listener_with_callback_and_bool(
                        "keydown",
                        on_key.as_ref().unchecked_ref(),
                        true,
                    );
                    *pointer_cb.borrow_mut() = Some(on_pointer);
                    *key_cb.borrow_mut() = Some(on_key);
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
            let _ = (root_id, open_attr);
            Box::pin(std::future::ready(false))
        }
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
