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
use vmux_ui::hooks::UiStateSnapshots;
use vmux_ui::surface::{PageMountConfig, Renderer};
use vmux_ui::transport::HostBinding;

use crate::Instance;
use crate::event_request::EventOutcome;
use crate::page_dom_converter::{LiveElements, MountedBacking};

pub type PageComponent = fn() -> Element;

pub struct PageDom {
    dom: VirtualDom,
    component: PageComponent,
    contexts: crate::instance::Contexts,
    mutations: MutationState,
    unflushed: bool,
    rebuilt: bool,
    snapshots: UiStateSnapshots,
    host: Option<HostBinding>,
    pub(crate) waker: Waker,
}

impl PageDom {
    pub fn mount(app: PageComponent, instance: Instance) -> Self {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| dioxus_html::set_event_converter(Box::new(LiveElements::default())));
        let snapshots = UiStateSnapshots::default();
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

    pub fn mount_with_host(app: PageComponent, instance: Instance, host: HostBinding) -> Self {
        let mut page = Self::mount(app, instance);
        page.dom.provide_root_context(host.clone());
        page.host = Some(host);
        page
    }

    pub fn rebuild(&mut self) -> Vec<u8> {
        if self.rebuilt {
            let readers = mem::take(&mut self.snapshots.0.borrow_mut().readers);
            let mut values = HashMap::new();
            for (id, read) in readers {
                if let Some(value) = read() {
                    values.insert(id, value);
                }
            }
            self.snapshots.0.borrow_mut().values = values;
            let (c, s, h) = (self.component, self.snapshots.clone(), self.host.clone());
            self.dom = VirtualDom::from(PageMountConfig::from((c, Renderer::Html, s, h)));
            for provide in self.contexts.0.borrow().iter() {
                provide(&self.dom);
            }
        }
        self.rebuilt = true;
        self.mutations = MutationState::default();
        self.dom.rebuild(&mut self.mutations);
        self.snapshots.0.borrow_mut().values.clear();
        self.unflushed = true;
        let mutations = self.mutations.export_memory();
        let mut ctx = Context::from_waker(&self.waker);
        let _ = pin!(self.dom.wait_for_work()).poll(&mut ctx);
        mutations
    }

    pub fn render(&mut self) -> Option<Vec<u8>> {
        if self.unflushed {
            return None;
        }
        let mut ctx = Context::from_waker(&self.waker);
        if !matches!(
            pin!(self.dom.wait_for_work()).poll(&mut ctx),
            Poll::Ready(())
        ) {
            return None;
        }
        self.dom.render_immediate(&mut self.mutations);
        self.unflushed = true;
        let mutations = self.mutations.export_memory();
        let mut ctx = Context::from_waker(&self.waker);
        let _ = pin!(self.dom.wait_for_work()).poll(&mut ctx);
        Some(mutations)
    }

    pub fn update_instance(&mut self, instance: Instance) {
        self.contexts = crate::instance::Contexts::from((instance, &self.dom));
        self.dom.mark_all_dirty();
    }

    pub fn flushed(&mut self) {
        self.unflushed = false;
    }

    pub fn awaiting_flush(&self) -> bool {
        self.unflushed
    }

    pub fn handle(
        &mut self,
        event: HtmlEvent,
        backing: impl RenderedElementBacking + Clone + 'static,
    ) -> EventOutcome {
        let data: Rc<dyn Any> = match event.data {
            EventData::Mounted => Rc::new(PlatformEventData::new(Box::new(MountedBacking::from(
                backing,
            )))),
            data => data.into_any(),
        };
        let dom_event = Event::new(data, event.bubbles);
        self.dom
            .runtime()
            .handle_event(&event.name, dom_event.clone(), event.element);
        EventOutcome::from((!dom_event.default_action_enabled(), !dom_event.propagates()))
    }
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests;
