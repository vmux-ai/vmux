use crate::cn::cn;
use crate::components::motion::use_presence;
use crate::components::popup::Dismissal;
use crate::focus::FocusTrap;
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use crate::transport::{HostBinding, HostEffect};
use dioxus::core::current_scope_id;
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DrawerSide {
    #[default]
    Right,
    Left,
    Bottom,
    Top,
}

#[component]
pub fn Drawer(
    open: bool,
    on_open_change: EventHandler<bool>,
    #[props(default)] side: DrawerSide,
    #[props(default)] title: String,
    #[props(default)] description: String,
    #[props(default)] class: String,
    #[props(default = rsx! {})] footer: Element,
    children: Element,
) -> Element {
    let presence = use_presence(open, 190);
    let panel_id = use_hook(|| format!("vmux-drawer-{}", current_scope_id().0));
    let title_id = format!("{panel_id}-title");
    let desc_id = format!("{panel_id}-desc");

    Dismissal::use_listener(
        open,
        EventHandler::new(move |()| on_open_change.call(false)),
    );

    if !presence.mounted {
        return rsx! {};
    }

    let mount_id = panel_id.clone();
    let drop_id = panel_id.clone();
    rsx! {
        div {
            "data-slot": "drawer-root",
            "data-state": presence.state,
            class: "fixed inset-0 z-[1000] bg-scrim backdrop-blur-[3px] data-[state=closed]:pointer-events-none data-[state=open]:animate-[dx-fade-in_160ms_ease-out_forwards] data-[state=closed]:opacity-0 data-[state=closed]:transition-opacity data-[state=closed]:duration-150 motion-reduce:animate-none motion-reduce:transition-none",
            onclick: move |_| on_open_change.call(false),
            onkeydown: move |event: KeyboardEvent| {
                if event.key() == Key::Escape {
                    event.prevent_default();
                    on_open_change.call(false);
                }
            },
            DrawerPanel {
                panel_id: mount_id,
                drop_id,
                title_id: (!title.is_empty()).then_some(title_id),
                desc_id: (!description.is_empty()).then_some(desc_id),
                side,
                state: presence.state,
                title,
                description,
                class,
                on_close: move |()| on_open_change.call(false),
                footer,
                {children}
            }
        }
    }
}

#[component]
fn DrawerPanel(
    panel_id: String,
    drop_id: String,
    title_id: Option<String>,
    desc_id: Option<String>,
    side: DrawerSide,
    state: &'static str,
    title: String,
    description: String,
    class: String,
    on_close: EventHandler<()>,
    footer: Element,
    children: Element,
) -> Element {
    let mount_id = panel_id.clone();
    let heading_id = title_id.clone();
    let body_desc_id = desc_id.clone();
    use_drop(move || {
        let trap = FocusTrap {
            element_id: drop_id,
        };
        HostBinding::emit_effect(HostEffect::from((&trap, false)));
    });
    let side_class = match side {
        DrawerSide::Right => {
            "inset-y-0 right-0 h-full w-full max-w-md border-l data-[state=open]:animate-[vmux-drawer-in-right_220ms_var(--ease-out)_forwards] data-[state=closed]:animate-[vmux-drawer-out-right_180ms_ease-in_forwards]"
        }
        DrawerSide::Left => {
            "inset-y-0 left-0 h-full w-full max-w-md border-r data-[state=open]:animate-[vmux-drawer-in-left_220ms_var(--ease-out)_forwards] data-[state=closed]:animate-[vmux-drawer-out-left_180ms_ease-in_forwards]"
        }
        DrawerSide::Bottom => {
            "inset-x-0 bottom-0 max-h-[85vh] w-full rounded-t-2xl border-t data-[state=open]:animate-[vmux-drawer-in-bottom_220ms_var(--ease-out)_forwards] data-[state=closed]:animate-[vmux-drawer-out-bottom_180ms_ease-in_forwards]"
        }
        DrawerSide::Top => {
            "inset-x-0 top-0 max-h-[85vh] w-full rounded-b-2xl border-b data-[state=open]:animate-[vmux-drawer-in-top_220ms_var(--ease-out)_forwards] data-[state=closed]:animate-[vmux-drawer-out-top_180ms_ease-in_forwards]"
        }
    };
    rsx! {
        div {
            id: panel_id,
            role: "dialog",
            tabindex: "-1",
            aria_modal: true,
            aria_labelledby: title_id,
            aria_describedby: desc_id,
            "data-slot": "drawer-panel",
            "data-state": state,
            onmounted: move |_| {
                let trap = FocusTrap {
                    element_id: mount_id.clone(),
                };
                HostBinding::emit_effect(HostEffect::from((&trap, true)));
                #[cfg(target_arch = "wasm32")]
                HostBinding::emit_effect(HostEffect::Focus {
                    element: mount_id.clone(),
                });
            },
            onclick: move |event: MouseEvent| event.stop_propagation(),
            class: cn([
                "fixed z-[1001] flex flex-col border-border bg-popover text-foreground shadow-[var(--shadow-modal)] focus:outline-none motion-reduce:animate-none",
                side_class,
                class.as_str(),
            ]),
            if !title.is_empty() || !description.is_empty() {
                div { class: "flex items-start justify-between gap-3 border-b border-border-subtle px-5 py-4",
                    div { class: "min-w-0 flex-1",
                        if !title.is_empty() {
                            h2 { id: heading_id, class: "m-0 text-base font-semibold tracking-[-0.015em] text-foreground", "{title}" }
                        }
                        if !description.is_empty() {
                            p { id: body_desc_id, class: "m-0 mt-1 text-xs leading-relaxed text-muted-foreground", "{description}" }
                        }
                    }
                    button {
                        r#type: "button",
                        aria_label: translate("common-close"),
                        class: "inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45",
                        onclick: move |_| on_close.call(()),
                        LineIconView { icon: LineIcon::X, class: "size-4".to_string() }
                    }
                }
            }
            div { class: "vmux-scroll-area min-h-0 flex-1 overflow-y-auto px-5 py-4",
                {children}
            }
            {footer}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn DrawerDemo() -> Element {
        rsx! {
            Drawer {
                open: true,
                side: DrawerSide::Right,
                title: "Inspector".to_string(),
                description: "Live entity state".to_string(),
                on_open_change: move |_| {},
                "Drawer body"
            }
        }
    }

    #[test]
    fn drawer_renders_dialog_semantics_and_title() {
        let mut dom = VirtualDom::new(DrawerDemo);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("role=\"dialog\""), "{html}");
        assert!(html.contains("aria-modal=true"), "{html}");
        assert!(html.contains("Inspector"), "{html}");
        assert!(html.contains("Drawer body"), "{html}");
    }
}
