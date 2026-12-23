use dioxus_core::VirtualDom;
use std::cell::RefCell;

type Provide = Box<dyn FnOnce(PageScope<'_>)>;
type Replay = Box<dyn Fn(&VirtualDom)>;

#[derive(Default)]
pub struct Instance(Option<Provide>);

impl<F> From<F> for Instance
where
    F: for<'a> FnOnce(PageScope<'a>) + 'static,
{
    fn from(provide: F) -> Self {
        Self(Some(Box::new(provide)))
    }
}

impl Instance {
    pub fn with_context<T: Clone + 'static>(self, value: T) -> Self {
        let previous = self.0;
        Self(Some(Box::new(move |scope: PageScope<'_>| {
            if let Some(provide) = previous {
                provide(PageScope(scope.0, scope.1));
            }
            scope.provide(value);
        })))
    }

    pub(crate) fn provide_to(self, dom: &VirtualDom) -> Contexts {
        let contexts = Contexts::default();
        if let Some(provide) = self.0 {
            provide(PageScope(dom, &contexts));
        }
        contexts
    }
}

#[derive(Default)]
pub(crate) struct Contexts(RefCell<Vec<Replay>>);

impl Contexts {
    pub(crate) fn provide_to(&self, dom: &VirtualDom) {
        for provide in self.0.borrow().iter() {
            provide(dom);
        }
    }

    fn retain<T: Clone + 'static>(&self, value: T) {
        self.0.borrow_mut().push(Box::new(move |dom| {
            dom.provide_root_context(value.clone());
        }));
    }
}

pub struct PageScope<'a>(&'a VirtualDom, &'a Contexts);

impl PageScope<'_> {
    pub fn provide<T: Clone + 'static>(&self, value: T) {
        self.1.retain(value.clone());
        self.0.provide_root_context(value);
    }
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests {
    use dioxus::prelude::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::PageDom;

    #[derive(Clone, Default)]
    struct Seen(Rc<RefCell<Option<String>>>);

    #[component]
    fn Reader() -> Element {
        let seen = try_consume_context::<String>();
        let capture = consume_context::<Seen>();
        *capture.0.borrow_mut() = seen;
        rsx! { div {} }
    }

    #[test]
    fn a_page_reads_its_instance_on_the_render_that_builds_the_document() {
        let capture = Seen::default();
        let provided = capture.clone();

        let mut page = PageDom::mount(
            Reader,
            Instance::from(move |scope: PageScope<'_>| {
                scope.provide(provided);
                scope.provide("the failure".to_string());
            }),
        );
        page.rebuild();

        assert_eq!(capture.0.borrow().clone(), Some("the failure".to_string()));
    }
}
