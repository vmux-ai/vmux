use dioxus::core::Runtime;
use dioxus::prelude::try_consume_context;

pub use events::{
    SurfaceKeyCode, SurfaceKeyEvent, SurfaceKeyModifiers, SurfacePointerButton,
    SurfacePointerEvent, SurfacePointerKind, SurfaceTextChange, SurfaceWheelEvent,
};
pub use mount::{
    PageComponent, PageComponentCatalog, PageMount, PageMountConfig, PageMountTarget,
    PageRegistration, UiPagePlugin,
};
pub use spec::{SurfaceKind, SurfaceNodeSpec};
pub use style::{
    Axis, SemanticTone, SurfaceAlign, SurfaceBorder, SurfaceInsets, SurfaceJustify,
    SurfaceOverflow, SurfaceRole, SurfaceSize, SurfaceStyle, SurfaceWrap,
};
pub use template::{
    SURFACE_CHANGE_EVENT, SURFACE_KEY_EVENT, SURFACE_POINTER_EVENT, SURFACE_PRESS_EVENT,
    SURFACE_SPEC_ATTR, SURFACE_SUBMIT_EVENT, SURFACE_WHEEL_EVENT, SurfaceElement, SurfaceListener,
    SurfaceListeners,
};

mod events;
mod mount;
mod spec;
mod style;
mod template;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Renderer {
    #[default]
    Html,
    Tui,
}

pub fn use_renderer() -> Renderer {
    if Runtime::try_current().is_some() {
        return try_consume_context::<Renderer>().unwrap_or_default();
    }
    Renderer::Html
}

#[cfg(test)]
mod tests {
    use dioxus::core::{ScopeId, VirtualDom};
    use dioxus::prelude::VNode;

    use super::*;

    #[test]
    fn renderer_context_defaults_to_html_and_reads_tui_when_provided() {
        assert_eq!(use_renderer(), Renderer::Html);

        let html_dom = VirtualDom::new(VNode::empty);
        assert_eq!(
            html_dom.runtime().in_scope(ScopeId::ROOT, use_renderer),
            Renderer::Html
        );

        let tui_dom = VirtualDom::new(VNode::empty);
        tui_dom.provide_root_context(Renderer::Tui);
        assert_eq!(
            tui_dom.runtime().in_scope(ScopeId::ROOT, use_renderer),
            Renderer::Tui
        );
    }
}
