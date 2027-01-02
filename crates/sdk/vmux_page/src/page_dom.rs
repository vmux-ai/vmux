use std::any::Any;
use std::collections::HashMap;
use std::future::Future;
use std::mem;
use std::pin::pin;
use std::rc::Rc;
use std::sync::Once;
use std::task::{Context, Poll, Waker};

use dioxus_core::{Element, Event, VirtualDom};
use dioxus_html::{EventData, HtmlEvent, PlatformEventData, RenderedElementBacking};
use dioxus_interpreter_js::MutationState;
use vmux_ui::hooks::StateSnapshots;
use vmux_ui::surface::{PageMountConfig, Renderer};
use vmux_ui::transport::HostBinding;

use crate::Instance;
use crate::event_request::EventOutcome;
use crate::page_dom_converter::{LiveElements, MountedBacking};

pub type PageComponent = fn() -> Element;

pub struct Dom {
    dom: VirtualDom,
    component: PageComponent,
    contexts: crate::instance::Contexts,
    mutations: MutationState,
    pub unflushed: bool,
    rebuilt: bool,
    snapshots: StateSnapshots,
    host: Option<HostBinding>,
    pub(crate) waker: Waker,
}

impl From<(PageComponent, Instance)> for Dom {
    fn from((app, instance): (PageComponent, Instance)) -> Self {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| dioxus_html::set_event_converter(Box::new(LiveElements::default())));
        let snapshots = StateSnapshots::default();
        let dom = VirtualDom::from(PageMountConfig::from((
            app,
            Renderer::Html,
            snapshots.clone(),
            None,
        )));
        let contexts = crate::instance::Contexts::from((instance, &dom));
        Self {
            dom,
            component: app,
            contexts,
            mutations: MutationState::default(),
            unflushed: false,
            rebuilt: false,
            snapshots,
            host: None,
            waker: Waker::noop().clone(),
        }
    }
}

impl From<(PageComponent, Instance, HostBinding)> for Dom {
    fn from((app, instance, host): (PageComponent, Instance, HostBinding)) -> Self {
        let mut page = Self::from((app, instance));
        page.dom.provide_root_context(host.clone());
        page.host = Some(host);
        page
    }
}

impl From<&mut Dom> for Vec<u8> {
    fn from(page: &mut Dom) -> Self {
        if page.rebuilt {
            let readers = mem::take(&mut page.snapshots.0.borrow_mut().readers);
            let mut values = HashMap::new();
            for (id, read) in readers {
                if let Some(value) = read() {
                    values.insert(id, value);
                }
            }
            page.snapshots.0.borrow_mut().values = values;
            let (c, s, h) = (page.component, page.snapshots.clone(), page.host.clone());
            page.dom = VirtualDom::from(PageMountConfig::from((c, Renderer::Html, s, h)));
            for provide in page.contexts.0.borrow().iter() {
                provide(&page.dom);
            }
        }
        page.rebuilt = true;
        page.mutations = MutationState::default();
        page.dom.rebuild(&mut page.mutations);
        page.snapshots.0.borrow_mut().values.clear();
        page.unflushed = true;
        let mutations = page.mutations.export_memory();
        let mut ctx = Context::from_waker(&page.waker);
        let _ = pin!(page.dom.wait_for_work()).poll(&mut ctx);
        mutations
    }
}

impl From<&mut Dom> for Option<Vec<u8>> {
    fn from(page: &mut Dom) -> Self {
        if page.unflushed {
            return None;
        }
        let mut ctx = Context::from_waker(&page.waker);
        if !matches!(
            pin!(page.dom.wait_for_work()).poll(&mut ctx),
            Poll::Ready(())
        ) {
            return None;
        }
        page.dom.render_immediate(&mut page.mutations);
        page.unflushed = true;
        let mutations = page.mutations.export_memory();
        let mut ctx = Context::from_waker(&page.waker);
        let _ = pin!(page.dom.wait_for_work()).poll(&mut ctx);
        Some(mutations)
    }
}

#[cfg(any(native_webview, test))]
pub(crate) struct DomRebound;

#[cfg(any(native_webview, test))]
impl From<(&mut Dom, Instance)> for DomRebound {
    fn from((page, instance): (&mut Dom, Instance)) -> Self {
        page.contexts = crate::instance::Contexts::from((instance, &page.dom));
        page.dom.mark_all_dirty();
        Self
    }
}

impl<B: RenderedElementBacking + Clone + 'static> From<(&mut Dom, HtmlEvent, B)> for EventOutcome {
    fn from((page, event, backing): (&mut Dom, HtmlEvent, B)) -> Self {
        let data: Rc<dyn Any> = match event.data {
            EventData::Mounted => Rc::new(PlatformEventData::new(Box::new(MountedBacking::from(
                backing,
            )))),
            data => data.into_any(),
        };
        let dom_event = Event::new(data, event.bubbles);
        page.dom
            .runtime()
            .handle_event(&event.name, dom_event.clone(), event.element);
        Self::from((!dom_event.default_action_enabled(), !dom_event.propagates()))
    }
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests;
