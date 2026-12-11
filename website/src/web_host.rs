use vmux_ui::transport::event_listener::EventListenerError;
use vmux_ui::transport::{BytesListener, PageHost};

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
            use wasm_bindgen::JsCast;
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
            use wasm_bindgen::JsCast;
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
                let style = html.style();
                let _ = style.set_property("left", &format!("{:.1}px", rect.left().max(8.0)));
                let _ = style.set_property("top", &format!("{:.1}px", rect.bottom() + 6.0));
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = element_id;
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
            use wasm_bindgen::JsCast;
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
