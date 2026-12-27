use std::any::Any;
use std::future::Future;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use dioxus_core::{Element, Event, VirtualDom};
use dioxus_html::{EventData, HtmlEvent, PlatformEventData, RenderedElementBacking};
use dioxus_interpreter_js::MutationState;
use vmux_ui::hooks::UiStateSnapshots;
use vmux_ui::surface::Renderer;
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
}

impl PageDom {
    pub fn mount(app: PageComponent, instance: Instance) -> Self {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| dioxus_html::set_event_converter(Box::new(LiveElements::new())));
        let dom = VirtualDom::new(app);
        let contexts = instance.provide_to(&dom);
        let snapshots = UiStateSnapshots::default();
        dom.provide_root_context(Renderer::Html);
        dom.provide_root_context(snapshots.clone());
        Self {
            dom,
            component: app,
            contexts,
            mutations: MutationState::default(),
            unflushed: false,
            rebuilt: false,
            snapshots,
            host: None,
        }
    }

    pub fn mount_with_host(app: PageComponent, instance: Instance, host: HostBinding) -> Self {
        let mut page = Self::mount(app, instance);
        page.dom.provide_root_context(host.clone());
        page.host = Some(host);
        page
    }

    pub fn rebuild(&mut self) -> Vec<u8> {
        self.rebuild_with_waker(Waker::noop())
    }

    pub fn rebuild_with_waker(&mut self, waker: &Waker) -> Vec<u8> {
        if self.rebuilt {
            self.snapshots.capture();
            let dom = VirtualDom::new(self.component);
            self.contexts.provide_to(&dom);
            dom.provide_root_context(Renderer::Html);
            dom.provide_root_context(self.snapshots.clone());
            if let Some(host) = &self.host {
                dom.provide_root_context(host.clone());
            }
            self.dom = dom;
        }
        self.rebuilt = true;
        self.mutations = MutationState::default();
        self.dom.rebuild(&mut self.mutations);
        self.snapshots.finish_restore();
        self.unflushed = true;
        let mutations = self.mutations.export_memory();
        let _ = self.has_work(waker);
        mutations
    }

    pub fn render(&mut self) -> Option<Vec<u8>> {
        self.render_with_waker(Waker::noop())
    }

    pub fn render_with_waker(&mut self, waker: &Waker) -> Option<Vec<u8>> {
        if self.unflushed || !self.has_work(waker) {
            return None;
        }
        self.dom.render_immediate(&mut self.mutations);
        self.unflushed = true;
        let mutations = self.mutations.export_memory();
        let _ = self.has_work(waker);
        Some(mutations)
    }

    pub fn update_instance(&mut self, instance: Instance) {
        self.contexts = instance.provide_to(&self.dom);
        self.dom.mark_all_dirty();
    }

    fn has_work(&mut self, waker: &Waker) -> bool {
        let mut ctx = Context::from_waker(waker);
        matches!(
            std::pin::pin!(self.dom.wait_for_work()).poll(&mut ctx),
            Poll::Ready(())
        )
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
        EventOutcome::from_event(!dom_event.default_action_enabled(), !dom_event.propagates())
    }

    pub async fn wait_for_work(&mut self) {
        self.dom.wait_for_work().await;
    }
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests;
