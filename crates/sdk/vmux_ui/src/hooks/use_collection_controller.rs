use dioxus::prelude::*;

use crate::components::manager::ManagerView;

#[derive(PartialEq)]
pub struct CollectionController<F: 'static> {
    pub query: Signal<String>,
    pub view: Signal<ManagerView>,
    pub filters: Signal<Vec<F>>,
}

impl<F: 'static> Clone for CollectionController<F> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<F: 'static> Copy for CollectionController<F> {}

pub fn use_collection_controller<F: 'static>(initial_view: ManagerView) -> CollectionController<F> {
    CollectionController {
        query: use_signal(String::new),
        view: use_signal(|| initial_view),
        filters: use_signal(Vec::new),
    }
}
