use std::cell::Cell;
use std::rc::Rc;

use crate::transport::HostBinding;
use dioxus::prelude::*;

pub fn use_selector(
    selected: impl Fn() -> usize + Copy + 'static,
    item_id: impl Fn(usize) -> String + 'static,
) {
    let mounted = use_hook(|| Rc::new(Cell::new(false)));
    use_effect(move || {
        let id = item_id(selected());
        if !mounted.replace(true) {
            return;
        }
        let _ = HostBinding::with_current(|host| host.scroll_element_into_view(&id));
    });
}
