use std::rc::Rc;

use crate::cn::cn;
use crate::components::popup::{Surface, SurfaceRuntime, SurfaceStyle, use_dismissal};
use crate::navigation::ListNavIntent;
use crate::transport::{DismissWatch, HostEffect};
use dioxus::core::{Task, current_scope_id};
use dioxus::prelude::*;

#[derive(Props, Clone, PartialEq)]
pub struct ContextMenuProps {
    #[props(default = ReadSignal::new(Signal::new(false)))]
    pub disabled: ReadSignal<bool>,
    #[props(default)]
    pub open: ReadSignal<Option<bool>>,
    #[props(default)]
    pub default_open: bool,
    #[props(default)]
    pub on_open_change: Callback<bool>,
    #[props(default = ReadSignal::new(Signal::new(true)))]
    pub roving_loop: ReadSignal<bool>,
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct ContextMenuTriggerProps {
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct ContextMenuContentProps {
    #[props(default)]
    pub id: ReadSignal<Option<String>>,
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct ContextMenuItemProps {
    #[props(default = ReadSignal::new(Signal::new(false)))]
    pub disabled: ReadSignal<bool>,
    #[props(default, into)]
    pub value: String,
    #[props(default)]
    pub index: Option<usize>,
    #[props(default)]
    pub on_select: Callback<String>,
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Clone, Copy)]
struct ContextMenuState {
    open: Signal<bool>,
    position: Signal<(i32, i32)>,
    activation: Signal<u64>,
    focused: Signal<Option<usize>>,
    max_index: Signal<usize>,
    next_index: Signal<usize>,
    disabled: ReadSignal<bool>,
    roving_loop: ReadSignal<bool>,
    on_open_change: Callback<bool>,
    set_open: Callback<bool>,
}

#[component]
pub fn ContextMenu(props: ContextMenuProps) -> Element {
    let controlled = props.open;
    let mut open = use_signal(|| controlled().unwrap_or(props.default_open));
    let position = use_signal(|| (0, 0));
    let activation = use_signal(|| 0u64);
    let focused = use_signal(|| None);
    let max_index = use_signal(|| 0usize);
    let next_index = use_signal(|| 0usize);
    let on_open_change = use_callback(move |next: bool| props.on_open_change.call(next));
    let set_open = use_callback(move |next: bool| {
        open.set(next);
        if !next {
            let mut focused = focused;
            let mut next_index = next_index;
            let mut max_index = max_index;
            focused.set(None);
            next_index.set(0);
            max_index.set(0);
        }
        on_open_change.call(next);
    });
    let state = use_context_provider(|| ContextMenuState {
        open,
        position,
        activation,
        focused,
        max_index,
        next_index,
        disabled: props.disabled,
        roving_loop: props.roving_loop,
        on_open_change,
        set_open,
    });

    use_effect(move || {
        if let Some(value) = controlled() {
            open.set(value);
            if !value {
                let mut focused = focused;
                let mut next_index = next_index;
                let mut max_index = max_index;
                focused.set(None);
                next_index.set(0);
                max_index.set(0);
            }
        }
    });
    use_drop(move || {
        if *open.peek() {
            state.on_open_change.call(false);
        }
    });

    rsx! {
        div {
            "data-state": if (state.open)() { "open" } else { "closed" },
            "data-disabled": (state.disabled)(),
            ..props.attributes,
            {props.children}
        }
    }
}

#[component]
pub fn ContextMenuTrigger(props: ContextMenuTriggerProps) -> Element {
    let mut state: ContextMenuState = use_context();

    rsx! {
        div {
            role: "button",
            aria_haspopup: "menu",
            aria_expanded: (state.open)(),
            user_select: "none",
            oncontextmenu: move |event: Event<MouseData>| {
                if !(state.disabled)() {
                    state.position.set((
                        event.data().client_coordinates().x as i32,
                        event.data().client_coordinates().y as i32,
                    ));
                    let activation = *state.activation.peek();
                    state.activation.set(activation.wrapping_add(1));
                    state.focused.set(None);
                    state.set_open.call(true);
                    event.prevent_default();
                    event.stop_propagation();
                }
            },
            ..props.attributes,
            {props.children}
        }
    }
}

#[component]
pub fn ContextMenuContent(props: ContextMenuContentProps) -> Element {
    let mut state: ContextMenuState = use_context();
    let overlay_id = use_hook(|| format!("vmux-context-menu-{}", current_scope_id().0));
    let (x, y) = (state.position)();
    let animation = Surface::ENTER;
    let motion_style = String::from(SurfaceStyle);
    let open = (state.open)();
    use_dismissal(
        open,
        EventHandler::new(move |()| state.set_open.call(false)),
    );
    let mut outside_watch = use_signal(|| None::<Task>);
    let watch_id = overlay_id.clone();
    use_effect(use_reactive!(|open| {
        if let Some(task) = outside_watch.write().take() {
            task.cancel();
        }
        if !open {
            return;
        }
        let id = watch_id.clone();
        outside_watch.set(Some(spawn(async move {
            if (DismissWatch::Outside {
                element: id,
                open_attribute: None,
            })
            .await
            {
                state.set_open.call(false);
            }
        })));
    }));
    use_drop(move || {
        if let Some(task) = outside_watch.write().take() {
            task.cancel();
        }
    });

    if !open {
        return rsx! {};
    }

    let mount_id = overlay_id.clone();
    rsx! {
        div {
            id: overlay_id,
            popover: "manual",
            class: "fixed inset-0 z-[1000] m-0 h-screen w-screen max-h-none max-w-none border-0 bg-transparent p-0 outline-none",
            style: motion_style,
            "data-vmux-popup-kind": <&str>::from(Surface::Context),
            "data-vmux-popup-x": "{x}",
            "data-vmux-popup-y": "{y}",
            "data-vmux-popup-activation": "{(state.activation)()}",
            tabindex: "-1",
            onmounted: move |_| {
                let _ = bool::from(HostEffect::RunScript {
                    script: String::from(SurfaceRuntime),
                });
                let _ = bool::from(HostEffect::ShowPopover {
                    element: mount_id.clone(),
                });
                let _ = bool::from(HostEffect::Focus {
                    element: mount_id.clone(),
                });
            },
            onpointerdown: move |event| {
                event.prevent_default();
                state.set_open.call(false);
            },
            oncontextmenu: move |event| {
                event.prevent_default();
                state.set_open.call(false);
            },
            onkeydown: move |event: Event<KeyboardData>| {
                let len = (state.max_index)().saturating_add(1);
                match ListNavIntent::try_from((
                    len,
                    (state.focused)(),
                    (state.roving_loop)(),
                    &event.key(),
                )) {
                    Ok(ListNavIntent::Cancel) => state.set_open.call(false),
                    Ok(ListNavIntent::Move(next)) => state.focused.set(Some(next)),
                    _ => return,
                }
                event.prevent_default();
            },
            div {
                id: props.id,
                role: "menu",
                aria_orientation: "vertical",
                class: "fixed z-[1000] min-w-[132px] max-w-[calc(100vw-12px)] max-h-[calc(100vh-12px)] overflow-y-auto rounded-md border border-border bg-popover p-0.5 text-foreground shadow-md {animation}",
                style: "left:clamp(6px, {x}px, calc(100vw - 140px));top:clamp(6px, {y}px, calc(100vh - 32px));",
                onpointerdown: move |event| event.stop_propagation(),
                oncontextmenu: move |event| {
                    event.prevent_default();
                    event.stop_propagation();
                },
                ..props.attributes,
                {props.children}
            }
        }
    }
}

#[component]
pub fn ContextMenuItem(props: ContextMenuItemProps) -> Element {
    let mut state: ContextMenuState = use_context();
    let auto_index = use_hook(|| {
        let mut counter = state.next_index;
        let current = *counter.peek();
        counter.set(current.saturating_add(1));
        current
    });
    let index = props.index.unwrap_or(auto_index);
    let disabled = (props.disabled)() || (state.disabled)();
    let mut item_ref: Signal<Option<Rc<MountedData>>> = use_signal(|| None);

    use_effect(move || {
        if index > (state.max_index)() {
            state.max_index.set(index);
        }
    });
    use_effect(move || {
        if (state.open)()
            && (state.focused)() == Some(index)
            && let Some(item) = item_ref()
        {
            spawn(async move {
                if let Err(error) = item.set_focus(true).await {
                    tracing::warn!("focusing a context menu item failed: {error:?}");
                }
            });
        }
    });

    let click_value = props.value.clone();
    let key_value = props.value;

    rsx! {
        div {
            role: "menuitem",
            tabindex: if (state.focused)() == Some(index) { "0" } else { "-1" },
            aria_disabled: disabled,
            "data-disabled": disabled,
            class: "flex min-h-6 max-w-full cursor-pointer select-none items-center overflow-hidden text-ellipsis whitespace-nowrap rounded px-2 py-0.5 text-xs leading-4 text-muted-foreground outline-none transition-colors data-[disabled=true]:cursor-not-allowed data-[disabled=true]:opacity-50 hover:bg-accent hover:text-foreground focus:bg-accent focus:text-foreground",
            onmounted: move |event| item_ref.set(Some(event.data())),
            onpointerenter: move |_| state.focused.set(Some(index)),
            onpointerdown: move |event| {
                if !disabled {
                    props.on_select.call(click_value.clone());
                    state.set_open.call(false);
                }
                event.prevent_default();
                event.stop_propagation();
            },
            onkeydown: move |event: Event<KeyboardData>| {
                let select = match event.key() {
                    Key::Enter => true,
                    Key::Character(value) => value == " ",
                    _ => false,
                };
                if select {
                    if !disabled {
                        props.on_select.call(key_value.clone());
                        state.set_open.call(false);
                    }
                    event.prevent_default();
                    event.stop_propagation();
                }
            },
            ..props.attributes,
            {props.children}
        }
    }
}

#[component]
pub fn FloatingContextMenu(
    open: bool,
    x: f64,
    y: f64,
    #[props(default)] clamp_x: Option<f64>,
    #[props(default)] clamp_y: Option<f64>,
    #[props(default)] class: String,
    #[props(default = 998)] z_index: u32,
    on_dismiss: EventHandler<()>,
    children: Element,
) -> Element {
    use_dismissal(open, on_dismiss);
    if !open {
        return rsx! {};
    }
    let panel_z = z_index.saturating_add(1);
    let left = match clamp_x {
        Some(limit) => format!("clamp(8px, {x}px, 100dvw - {limit}px)"),
        None => format!("{x}px"),
    };
    let top = match clamp_y {
        Some(limit) => format!("clamp(8px, {y}px, 100dvh - {limit}px)"),
        None => format!("{y}px"),
    };
    let panel_style = format!(
        "left:{left};top:{top};z-index:{panel_z};{}",
        String::from(SurfaceStyle)
    );
    let scrim_style = format!("z-index:{z_index};");
    let panel_class = cn([
        "fixed min-w-[180px] origin-top-left rounded-lg bg-background p-1 text-xs text-foreground shadow-[0_12px_40px_rgba(0,0,0,0.28),inset_0_0_0_1px_var(--border)]",
        Surface::ENTER,
        class.as_str(),
    ]);
    rsx! {
        div {
            class: "fixed inset-0",
            style: "{scrim_style}",
            onpointerdown: move |event| {
                event.prevent_default();
                on_dismiss.call(());
            },
            oncontextmenu: move |event| {
                event.prevent_default();
                on_dismiss.call(());
            },
        }
        div {
            role: "menu",
            aria_orientation: "vertical",
            tabindex: "-1",
            class: panel_class,
            style: "{panel_style}",
            onpointerdown: move |event| event.stop_propagation(),
            onclick: move |event| event.stop_propagation(),
            oncontextmenu: move |event| {
                event.prevent_default();
                event.stop_propagation();
            },
            onkeydown: move |event: KeyboardEvent| {
                if event.key() == Key::Escape {
                    event.prevent_default();
                    on_dismiss.call(());
                }
            },
            {children}
        }
    }
}

#[cfg(test)]
mod tests {
    use dioxus::core::{AttributeValue, Mutation, VirtualDom};
    use dioxus_html::{
        Code, EventData, Location, Modifiers, SerializedHtmlEventConverter, SerializedKeyboardData,
        SerializedMouseData,
    };
    use std::cell::RefCell;

    use super::*;

    #[derive(Clone, Default)]
    struct MenuProbe {
        opened: Rc<RefCell<Vec<bool>>>,
        selected: Rc<RefCell<Vec<String>>>,
    }

    #[component]
    fn GestureMenu() -> Element {
        let probe = use_context::<MenuProbe>();
        let opened = probe.opened;
        let selected = probe.selected;
        rsx! {
            ContextMenu {
                on_open_change: move |open| opened.borrow_mut().push(open),
                ContextMenuTrigger { "row" }
                ContextMenuContent { ContextMenuItem {
                        index: 0usize,
                        value: "archive",
                        on_select: move |value| selected.borrow_mut().push(value),
                        "Archive"
                    }
                }
            }
        }
    }

    #[test]
    fn right_click_declares_a_popup_in_the_first_frame_and_selection_closes_immediately() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let probe = MenuProbe::default();
        let mut dom = VirtualDom::new(GestureMenu);
        dom.provide_root_context(probe.clone());
        let initial = dom.rebuild_to_vec();
        let mut trigger = None;
        for edit in initial.edits {
            if let Mutation::NewEventListener { name, id } = edit
                && name == "contextmenu"
            {
                trigger = Some(id);
            }
        }
        let data = EventData::Mouse(SerializedMouseData::default());
        dom.runtime().handle_event(
            "contextmenu",
            Event::new(data.into_any(), true),
            trigger.unwrap(),
        );
        let opened = dom.render_immediate_to_vec();
        let mut declared = false;
        let mut select = None;
        for edit in opened.edits {
            match edit {
                Mutation::SetAttribute {
                    name: "data-vmux-popup-kind",
                    value: AttributeValue::Text(value),
                    ..
                } if value == "context" => declared = true,
                Mutation::NewEventListener { name, id } if name == "keydown" => select = Some(id),
                _ => {}
            }
        }
        assert!(declared);
        assert_eq!(*probe.opened.borrow(), [true]);
        let data = EventData::Keyboard(SerializedKeyboardData::new(
            Key::Enter,
            Code::Enter,
            Location::Standard,
            false,
            Modifiers::empty(),
            false,
        ));
        dom.runtime().handle_event(
            "keydown",
            Event::new(data.into_any(), true),
            select.unwrap(),
        );
        dom.render_immediate_to_vec();
        assert_eq!(*probe.selected.borrow(), ["archive"]);
        assert_eq!(*probe.opened.borrow(), [true, false]);
        assert!(!dioxus_ssr::render(&dom).contains("role=\"menu\""));
    }
}
