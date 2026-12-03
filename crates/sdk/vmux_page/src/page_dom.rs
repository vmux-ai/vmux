use std::rc::Rc;

use dioxus_core::{Element, Event, VirtualDom};
use dioxus_html::{EventData, HtmlEvent, PlatformEventData, RenderedElementBacking};
use dioxus_interpreter_js::MutationState;

use crate::event_request::EventOutcome;
use crate::page_dom_converter::{LiveElements, MountedBacking};

use std::future::Future;
use std::task::{Context, Poll, Waker};

pub type PageComponent = fn() -> Element;

pub struct PageDom {
    dom: VirtualDom,
    component: PageComponent,
    contexts: crate::instance::Contexts,
    mutations: MutationState,
    unflushed: bool,
    rebuilt: bool,
    snapshots: vmux_ui::hooks::UiStateSnapshots,
    host: Option<vmux_ui::transport::HostBinding>,
}

impl PageDom {
    pub fn mount(app: PageComponent, instance: crate::Instance) -> Self {
        Self::install_event_converter();

        let dom = VirtualDom::new(app);
        let contexts = instance.provide_to(&dom);
        let snapshots = vmux_ui::hooks::UiStateSnapshots::default();
        dom.provide_root_context(snapshots.clone());
        let host = vmux_ui::transport::HostScope::binding();
        if let Some(host) = &host {
            dom.provide_root_context(host.clone());
        }

        Self {
            dom,
            component: app,
            contexts,
            mutations: MutationState::default(),
            unflushed: false,
            rebuilt: false,
            snapshots,
            host,
        }
    }

    fn install_event_converter() {
        static ONCE: std::sync::Once = std::sync::Once::new();

        ONCE.call_once(|| {
            dioxus_html::set_event_converter(Box::new(LiveElements::new()));
        });
    }

    pub fn rebuild(&mut self) -> Vec<u8> {
        self.rebuild_with_waker(Waker::noop())
    }

    pub fn rebuild_with_waker(&mut self, waker: &Waker) -> Vec<u8> {
        if self.rebuilt {
            self.snapshots.capture();
            let dom = VirtualDom::new(self.component);
            self.contexts.provide_to(&dom);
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
        self.arm_waker(waker);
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
        self.arm_waker(waker);
        Some(mutations)
    }

    pub fn update_instance(&mut self, instance: crate::Instance) {
        self.contexts = instance.provide_to(&self.dom);
        self.dom.mark_all_dirty();
    }

    fn has_work(&mut self, waker: &Waker) -> bool {
        let mut context = Context::from_waker(waker);

        matches!(
            std::pin::pin!(self.dom.wait_for_work()).poll(&mut context),
            Poll::Ready(())
        )
    }

    fn arm_waker(&mut self, waker: &Waker) {
        let mut context = Context::from_waker(waker);
        let _ = std::pin::pin!(self.dom.wait_for_work()).poll(&mut context);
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
        let HtmlEvent {
            element,
            name,
            bubbles,
            data,
        } = event;

        let data = match data {
            EventData::Mounted => Rc::new(PlatformEventData::new(Box::new(MountedBacking::from(
                backing,
            )))) as Rc<dyn std::any::Any>,
            data => data.into_any(),
        };
        let event = Event::new(data, bubbles);
        self.dom
            .runtime()
            .handle_event(&name, event.clone(), element);

        EventOutcome::new(!event.default_action_enabled())
    }

    pub async fn wait_for_work(&mut self) {
        self.dom.wait_for_work().await;
    }
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests;
