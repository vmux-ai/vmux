use std::collections::BTreeMap;
use std::time::Duration;

use crate::components::icon::Icon;
use crate::components::popup::{Dismissal, Surface};
use crate::i18n::translate;
use crate::primitives::{Attributes, ControlledState};
use dioxus::prelude::*;

#[derive(Clone, Copy)]
struct SelectState {
    open: Signal<bool>,
    disabled: ReadSignal<bool>,
    placeholder: ReadSignal<String>,
    selected_label: Signal<Option<String>>,
    focused_index: Signal<Option<usize>>,
    max_index: Signal<usize>,
    live_indices: Signal<BTreeMap<usize, usize>>,
    roving_loop: ReadSignal<bool>,
    listbox_id: Signal<String>,
    trigger_ref: Signal<Option<std::rc::Rc<MountedData>>>,
}

impl SelectState {
    fn close_and_focus_trigger(mut self) {
        self.open.set(false);
        self.focused_index.set(None);
        if let Some(trigger) = (self.trigger_ref)() {
            spawn(async move {
                let _ = trigger.set_focus(true).await;
            });
        }
    }
}

struct SelectValueContext<T: Clone + PartialEq + 'static> {
    value: Memo<Option<T>>,
    set_value: Callback<Option<T>>,
}

impl<T: Clone + PartialEq + 'static> Clone for SelectValueContext<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Clone + PartialEq + 'static> Copy for SelectValueContext<T> {}

#[derive(Clone, Copy)]
struct SelectOptionState {
    selected: Memo<bool>,
}

#[derive(Clone, Copy)]
struct SelectGroupState {
    disabled: ReadSignal<bool>,
}

#[derive(Props, Clone, PartialEq)]
pub struct SelectProps<T: Clone + PartialEq + 'static = String> {
    #[props(default)]
    pub value: ReadSignal<Option<Option<T>>>,
    #[props(default)]
    pub default_value: Option<T>,
    #[props(default)]
    pub on_value_change: Callback<Option<T>>,
    #[props(default)]
    pub disabled: ReadSignal<bool>,
    #[props(default)]
    pub name: ReadSignal<String>,
    #[props(default)]
    pub placeholder: ReadSignal<String>,
    #[props(default = ReadSignal::new(Signal::new(true)))]
    pub roving_loop: ReadSignal<bool>,
    #[props(default = ReadSignal::new(Signal::new(Duration::from_millis(1000))))]
    pub typeahead_timeout: ReadSignal<Duration>,
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct SelectTriggerProps {
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct SelectValueProps {
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
}

#[derive(Props, Clone, PartialEq)]
pub struct SelectListProps {
    #[props(default)]
    pub id: ReadSignal<Option<String>>,
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct SelectGroupProps {
    #[props(default)]
    pub disabled: ReadSignal<bool>,
    #[props(default)]
    pub id: ReadSignal<Option<String>>,
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct SelectOptionProps<T: Clone + PartialEq + 'static> {
    pub value: ReadSignal<T>,
    #[props(default)]
    pub text_value: ReadSignal<Option<String>>,
    #[props(default)]
    pub disabled: ReadSignal<bool>,
    #[props(default)]
    pub id: ReadSignal<Option<String>>,
    pub index: ReadSignal<usize>,
    #[props(default)]
    pub aria_label: Option<String>,
    #[props(default)]
    pub aria_roledescription: Option<String>,
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[component]
pub fn Select<T: Clone + PartialEq + 'static>(props: SelectProps<T>) -> Element {
    let owner = use_hook(|| dioxus::core::current_scope_id().0);
    let mut open = use_signal(|| false);
    let selected_label = use_signal(|| None::<String>);
    let focused_index = use_signal(|| None::<usize>);
    let max_index = use_signal(|| 0usize);
    let live_indices = use_signal(BTreeMap::<usize, usize>::new);
    let root_id = use_hook(|| format!("vmux-select-root-{owner}"));
    let listbox_id = use_signal(|| format!("vmux-select-list-{owner}"));
    let trigger_ref = use_signal(|| None::<std::rc::Rc<MountedData>>);
    let (value, set_value) =
        ControlledState::use_state(props.value, props.default_value, props.on_value_change);
    let mut selected_label_sync = selected_label;
    use_effect(move || {
        if value().is_none() {
            selected_label_sync.set(None);
        }
    });
    let mut focused_on_dismiss = focused_index;
    let state = use_context_provider(|| SelectState {
        open,
        disabled: props.disabled,
        placeholder: props.placeholder,
        selected_label,
        focused_index,
        max_index,
        live_indices,
        roving_loop: props.roving_loop,
        listbox_id,
        trigger_ref,
    });
    use_context_provider(|| SelectValueContext { value, set_value });
    Dismissal::use_listener(
        open(),
        EventHandler::new(move |()| {
            open.set(false);
            focused_on_dismiss.set(None);
        }),
    );
    let mut outside_open = open;
    let mut outside_focus = focused_index;
    let merged = Attributes::new()
        .class("relative")
        .attr("data-vmux-select-owner", owner.to_string())
        .merge(props.attributes);
    rsx! {
        div {
            id: "{root_id}",
            "data-state": if open() { "open" } else { "closed" },
            "data-vmux-select-open": if open() { "true" } else { "false" },
            "data-disabled": (props.disabled)(),
            onkeydown: move |event: KeyboardEvent| {
                if event.key() == Key::Escape && open() {
                    state.close_and_focus_trigger();
                    event.prevent_default();
                }
            },
            ..merged,
            if open() {
                SelectOutsideDismiss {
                    root_id: root_id.clone(),
                    ondismiss: move |()| {
                        outside_open.set(false);
                        outside_focus.set(None);
                    },
                }
            }
            {props.children}
        }
    }
}

#[component]
fn SelectOutsideDismiss(root_id: String, ondismiss: EventHandler<()>) -> Element {
    use_future(move || {
        let root_id = root_id.clone();
        async move {
            if crate::transport::HostBinding::watch_outside_dismiss(
                &root_id,
                Some("data-vmux-select-open"),
            )
            .await
            {
                ondismiss.call(());
            }
        }
    });
    rsx! {}
}

#[component]
pub fn SelectTrigger(props: SelectTriggerProps) -> Element {
    let mut state: SelectState = use_context();
    let is_open = (state.open)();
    let is_disabled = (state.disabled)();
    let merged = Attributes::new()
        .class("relative box-border flex cursor-pointer flex-row items-center justify-between gap-1.5 rounded-md border border-control-border bg-control-bg px-2.5 py-1.5 text-ui text-foreground shadow-[0_1px_2px_rgba(0,0,0,0.04)] transition-[background-color,border-color,box-shadow] hover:border-control-border-hover hover:bg-control-bg-hover focus-visible:border-control-border-focus focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/25 data-[state=open]:border-control-border-focus data-[state=open]:ring-2 data-[state=open]:ring-ring/25 data-[disabled=true]:cursor-not-allowed data-[disabled=true]:opacity-50")
        .merge(props.attributes);
    rsx! {
        button {
            r#type: "button",
            aria_haspopup: "listbox",
            aria_expanded: is_open,
            aria_controls: (state.listbox_id)(),
            "data-state": if is_open { "open" } else { "closed" },
            "data-disabled": is_disabled,
            disabled: is_disabled,
            onmounted: move |event| state.trigger_ref.set(Some(event.data())),
            onclick: move |_| {
                if !(state.disabled)() {
                    let next = !(state.open)();
                    state.open.set(next);
                    if next {
                        if (state.focused_index)().is_none() {
                            state.focused_index.set(Some(0));
                        }
                    } else {
                        state.focused_index.set(None);
                    }
                }
            },
            onkeydown: move |event: KeyboardEvent| {
                if (state.disabled)() {
                    return;
                }
                match event.key() {
                    Key::ArrowDown | Key::ArrowUp => {
                        state.open.set(true);
                        if (state.focused_index)().is_none() {
                            state.focused_index.set(Some(0));
                        }
                        event.prevent_default();
                    }
                    Key::Escape => {
                        state.close_and_focus_trigger();
                        event.prevent_default();
                    }
                    _ => {}
                }
            },
            ..merged,
            {props.children}
            Icon {
                class: "shrink-0",
                width: "20px",
                height: "20px",
                stroke: "currentColor",
                polyline { points: "6 9 12 15 18 9" }
            }
        }
    }
}

#[component]
pub fn SelectValue(props: SelectValueProps) -> Element {
    let state: SelectState = use_context();
    let label = (state.selected_label)().unwrap_or_else(|| {
        let placeholder = (state.placeholder)();
        if placeholder.is_empty() {
            translate("common-select")
        } else {
            placeholder
        }
    });
    rsx! {
        span {
            ..props.attributes,
            "{label}"
        }
    }
}

#[component]
pub fn SelectList(props: SelectListProps) -> Element {
    let mut state: SelectState = use_context();
    let animation = Surface::SELECT;
    let motion_style = Surface::style();
    let list_class = "absolute left-0 top-full z-[1000] mt-1 min-w-full origin-top rounded-lg border border-border bg-popover p-1 shadow-md will-change-opacity";
    let is_open = (state.open)();
    let resolved_id = (props.id)().unwrap_or_else(|| (state.listbox_id)());
    let merged = Attributes::new()
        .class(format!("{list_class} {animation}"))
        .style(motion_style)
        .attr("data-vmux-popup-kind", Surface::Select.kind())
        .merge(props.attributes);
    rsx! {
        div {
            id: resolved_id,
            role: "listbox",
            aria_hidden: !is_open,
            "data-state": if is_open { "open" } else { "closed" },
            onkeydown: move |event: KeyboardEvent| {
                let max = (state.max_index)();
                let looping = (state.roving_loop)();
                match event.key() {
                    Key::ArrowDown => {
                        let next = match (state.focused_index)() {
                            Some(index) if index < max => index + 1,
                            Some(_) if looping => 0,
                            Some(index) => index,
                            None => 0,
                        };
                        state.focused_index.set(Some(next));
                        event.prevent_default();
                    }
                    Key::ArrowUp => {
                        let next = match (state.focused_index)() {
                            Some(0) if looping => max,
                            Some(index) => index.saturating_sub(1),
                            None => max,
                        };
                        state.focused_index.set(Some(next));
                        event.prevent_default();
                    }
                    Key::Home => {
                        state.focused_index.set(Some(0));
                        event.prevent_default();
                    }
                    Key::End => {
                        state.focused_index.set(Some(max));
                        event.prevent_default();
                    }
                    Key::Escape => {
                        state.close_and_focus_trigger();
                        event.prevent_default();
                    }
                    _ => {}
                }
            },
            ..merged,
            {props.children}
        }
    }
}

#[component]
pub fn SelectGroup(props: SelectGroupProps) -> Element {
    use_context_provider(|| SelectGroupState {
        disabled: props.disabled,
    });
    rsx! {
        div {
            id: (props.id)(),
            role: "group",
            aria_disabled: (props.disabled)(),
            "data-disabled": (props.disabled)(),
            ..props.attributes,
            {props.children}
        }
    }
}

#[component]
pub fn SelectOption<T: Clone + PartialEq + 'static>(props: SelectOptionProps<T>) -> Element {
    let mut state: SelectState = use_context();
    let value_ctx: SelectValueContext<T> = use_context();
    let group_disabled = try_consume_context::<SelectGroupState>()
        .map(|group| (group.disabled)())
        .unwrap_or(false);
    let disabled = (props.disabled)() || (state.disabled)() || group_disabled;
    let option_id = use_hook(|| dioxus::core::current_scope_id().0);
    let index = (props.index)();
    let selected = use_memo(move || (value_ctx.value)().as_ref() == Some(&(props.value)()));
    let mut item_ref: Signal<Option<std::rc::Rc<MountedData>>> = use_signal(|| None);
    use_context_provider(|| SelectOptionState { selected });
    use_effect(move || {
        let current = (props.index)();
        let mut live = state.live_indices.write();
        if live.insert(option_id, current) != Some(current) {
            let next_max = live.values().copied().max().unwrap_or(0);
            drop(live);
            if *state.max_index.peek() != next_max {
                state.max_index.set(next_max);
            }
        }
    });
    use_drop(move || {
        let mut live = state.live_indices.write();
        if live.remove(&option_id).is_some() {
            let next_max = live.values().copied().max().unwrap_or(0);
            drop(live);
            if *state.max_index.peek() != next_max {
                state.max_index.set(next_max);
            }
        }
    });
    use_effect(move || {
        if selected()
            && let Some(label) = (props.text_value)()
        {
            state.selected_label.set(Some(label));
        }
    });
    use_effect(move || {
        if (state.open)()
            && (state.focused_index)() == Some((props.index)())
            && let Some(item) = item_ref()
        {
            spawn(async move {
                let _ = item.set_focus(true).await;
            });
        }
    });
    let merged = Attributes::new()
        .class("flex cursor-pointer items-center justify-between rounded-[calc(0.5rem-0.25rem)] px-3 py-2 text-sm hover:bg-accent hover:text-foreground focus-visible:outline-none data-[state=checked]:bg-foreground/[0.08] data-[state=checked]:text-foreground data-[disabled=true]:cursor-not-allowed data-[disabled=true]:text-muted-foreground")
        .merge(props.attributes);
    rsx! {
        div {
            id: (props.id)(),
            role: "option",
            tabindex: if (state.open)() && (state.focused_index)() == Some(index) { "0" } else { "-1" },
            aria_selected: if selected() { "true" } else { "false" },
            aria_disabled: if disabled { "true" } else { "false" },
            aria_label: props.aria_label,
            aria_roledescription: props.aria_roledescription,
            "data-state": if selected() { "checked" } else { "unchecked" },
            "data-disabled": disabled,
            onmounted: move |event| item_ref.set(Some(event.data())),
            onclick: move |_| {
                if (state.open)() && !disabled {
                    value_ctx.set_value.call(Some((props.value)()));
                    state.open.set(false);
                    state.focused_index.set(None);
                }
            },
            onkeydown: move |event: KeyboardEvent| {
                if !(state.open)() {
                    return;
                }
                let activate = match event.key() {
                    Key::Enter => true,
                    Key::Character(ref ch) => ch == " ",
                    _ => false,
                };
                if activate && !disabled {
                    value_ctx.set_value.call(Some((props.value)()));
                    state.close_and_focus_trigger();
                    event.prevent_default();
                }
            },
            ..merged,
            {props.children}
        }
    }
}

#[component]
pub fn SelectItemIndicator() -> Element {
    let option = try_consume_context::<SelectOptionState>();
    let visible = option.is_some_and(|state| (state.selected)());
    if !visible {
        return rsx! {};
    }
    rsx! {
        span {
            Icon {
                width: "1rem",
                height: "1rem",
                stroke: "currentColor",
                path { d: "M5 13l4 4L19 7" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn DemoSelect() -> Element {
        rsx! {
            Select::<String> {
                value: Some(Some("two".to_string())),
                SelectTrigger { SelectValue {} }
                SelectList {
                    SelectGroup {
                        SelectOption::<String> { value: "one".to_string(), index: 0usize, text_value: "First".to_string(), "First" SelectItemIndicator {} }
                        SelectOption::<String> { value: "two".to_string(), index: 1usize, text_value: "Second".to_string(), "Second" SelectItemIndicator {} }
                    }
                }
            }
        }
    }

    #[test]
    fn select_renders_initial_selected_label_while_closed() {
        let mut dom = VirtualDom::new(DemoSelect);
        dom.rebuild_in_place();
        dom.render_immediate_to_vec();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("Second"));
        assert!(html.contains("data-state=\"closed\""));
        assert!(html.contains("aria-selected=\"true\""));
    }
}
