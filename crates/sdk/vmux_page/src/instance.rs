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

pub struct InstanceContext<T>(pub Instance, pub T);

impl<T: Clone + 'static> From<InstanceContext<T>> for Instance {
    fn from(InstanceContext(instance, value): InstanceContext<T>) -> Self {
        let previous = instance.0;
        Self(Some(Box::new(move |scope: PageScope<'_>| {
            if let Some(provide) = previous {
                provide(PageScope(scope.0, scope.1));
            }
            (&scope).extend([value]);
        })))
    }
}

impl From<(Instance, &VirtualDom)> for Contexts {
    fn from((instance, dom): (Instance, &VirtualDom)) -> Self {
        let contexts = Self::default();
        if let Some(provide) = instance.0 {
            provide(PageScope(dom, &contexts));
        }
        contexts
    }
}

#[derive(Default)]
pub(crate) struct Contexts(pub(crate) RefCell<Vec<Replay>>);

pub struct PageScope<'a>(&'a VirtualDom, &'a Contexts);

impl<T: Clone + 'static> Extend<T> for &PageScope<'_> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, iter: I) {
        for value in iter {
            let retained = value.clone();
            self.1.0.borrow_mut().push(Box::new(move |dom| {
                dom.provide_root_context(retained.clone());
            }));
            self.0.provide_root_context(value);
        }
    }
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests {
    use dioxus::prelude::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::{PageComponent, PageDom};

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

        let mut page = PageDom::from((
            Reader as PageComponent,
            Instance::from(move |scope: PageScope<'_>| {
                (&scope).extend([provided]);
                (&scope).extend(["the failure".to_string()]);
            }),
        ));
        let _ = Vec::<u8>::from(&mut page);

        assert_eq!(capture.0.borrow().clone(), Some("the failure".to_string()));
    }
}
