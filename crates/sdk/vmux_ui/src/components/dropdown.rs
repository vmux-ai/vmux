use std::fmt;
use std::future::ready;

use crate::primitives::Attributes;
use crate::transport::{DismissWatch, HostBinding, HostEffect};
use dioxus::core::Task;
use dioxus::core::current_scope_id;
use dioxus::prelude::*;

pub use menu::{ActionMenu, MenuItem, MenuSeparator};
pub use selector::{DropdownOption, DropdownSelector};
pub use trigger::{DropdownToggleIndicator, DropdownTrigger};

use crate::cn::cn;
use crate::components::popup::{Surface, SurfaceRuntime, use_dismissal};

mod menu;
mod selector;
mod trigger;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum DropdownAlign {
    #[default]
    Start,
    End,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum DropdownPlacement {
    #[default]
    Bottom,
    Top,
    Right,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum DropdownOpenMode {
    #[default]
    Click,
    Hover,
}

#[derive(Clone, Copy)]
struct DropdownContext {
    dismiss: EventHandler<()>,
    hover_enter: EventHandler<()>,
    hover_leave: EventHandler<()>,
    manual: bool,
    activation: Signal<u64>,
    activate: Callback<()>,
}

#[derive(Clone, Copy, PartialEq)]
struct DropdownPopupOwner(usize);

impl DropdownPopupOwner {
    const CONNECTION_WATCHER: &str = include_str!("dropdown_connection_watcher.js");

    const KEYBOARD_SCRIPT: &str = include_str!("dropdown_keyboard.js");

    const POPUP_SCRIPT: &str = include_str!("dropdown_popup.js");
}

impl fmt::Display for DropdownPopupOwner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "vmux-dropdown-popup-{}", self.0)
    }
}

#[component]
pub fn Dropdown(
    open: bool,
    #[props(default)] class: String,
    #[props(default)] keyboard_navigation: bool,
    #[props(default)] dismiss_on_mouseleave: bool,
    on_dismiss: EventHandler<()>,
    children: Element,
) -> Element {
    let mut leave_task = use_signal(|| None::<Task>);
    let mut dismissing = use_signal(|| false);
    let mut activation = use_signal(|| 0u64);
    let activate = use_callback(move |()| {
        let next = activation.peek().wrapping_add(1);
        activation.set(next);
    });
    use_effect(use_reactive!(|(open, dismiss_on_mouseleave)| {
        let _ = (open, dismiss_on_mouseleave);
        if let Some(task) = leave_task.write().take() {
            task.cancel();
        }
        if open && *dismissing.peek() {
            dismissing.set(false);
        }
    }));
    use_drop(move || {
        if let Some(task) = leave_task.write().take() {
            task.cancel();
        }
    });
    let dismiss = use_callback(move |()| {
        if *dismissing.peek() {
            return;
        }
        dismissing.set(true);
        if let Some(task) = leave_task.write().take() {
            task.cancel();
        }
        on_dismiss.call(());
    });
    use_dismissal(open, dismiss);
    let hover_enter = use_callback(move |()| {
        if !dismiss_on_mouseleave {
            return;
        }
        if let Some(task) = leave_task.write().take() {
            task.cancel();
        }
    });
    let hover_leave = use_callback(move |()| {
        if !dismiss_on_mouseleave || !open {
            return;
        }
        if let Some(task) = leave_task.write().take() {
            task.cancel();
        }
        leave_task.set(Some(spawn(async move {
            crate::platform::Platform::Sleep(120).await;
            dismiss.call(());
        })));
    });
    use_context_provider(|| DropdownContext {
        dismiss,
        hover_enter,
        hover_leave,
        manual: dismiss_on_mouseleave,
        activation,
        activate,
    });
    let root_id = format!("vmux-dropdown-root-{}", current_scope_id().0);
    let layer = if open { "z-[100]" } else { "z-auto" };
    let duration = crate::motion::Motion::FEEDBACK_MS;
    let root_class = cn([
        "relative [&_button]:transition-[background-color,color,opacity,transform] [&_button]:duration-[var(--vmux-motion-ms)] [&_button]:ease-out [&_svg]:transition-transform [&_svg]:duration-[var(--vmux-motion-ms)] motion-reduce:[&_button]:transition-none motion-reduce:[&_svg]:transition-none",
        layer,
        class.as_str(),
    ]);
    rsx! {
        div {
            id: root_id.clone(),
            class: root_class,
            style: "--vmux-motion-ms:{duration}ms;",
            "data-vmux-dropdown-root": "",
            "data-vmux-dropdown-open": if open { "true" } else { "false" },
            "data-vmux-dropdown-activation": activation().to_string(),
            "data-vmux-dropdown-keyboard": if keyboard_navigation { "true" } else { "false" },
            onmouseenter: move |_| hover_enter.call(()),
            onmouseleave: move |_| hover_leave.call(()),
            onkeydown: move |event: KeyboardEvent| {
                if open && event.key() == Key::Escape {
                    event.prevent_default();
                    event.stop_propagation();
                    dismiss.call(());
                }
            },
            if open {
                if keyboard_navigation {
                    DropdownKeyboardNavigation { root_id: root_id.clone() }
                }
            }
            {children}
        }
    }
}

#[component]
pub fn DropdownPopup(
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    #[props(default)] onclick: Option<EventHandler<MouseEvent>>,
    #[props(default)] align: DropdownAlign,
    #[props(default)] placement: DropdownPlacement,
    #[props(default)] match_width: bool,
    #[props(default)] horizontal_inset: f64,
    #[props(default = 4.0)] gap: f64,
    children: Element,
) -> Element {
    let owner = DropdownPopupOwner(current_scope_id().0);
    let context = use_context::<DropdownContext>();
    let activation = (context.activation)();
    let mut registered = use_signal(|| None::<u64>);
    let mut listener = use_signal(|| None::<Task>);
    let install = use_callback(move |activation: u64| {
        if let Some(task) = listener.write().take() {
            task.cancel();
        }
        registered.set(Some(activation));
        let popup_id = owner.to_string();
        let watch = HostBinding::try_from(())
            .ok()
            .and_then(|binding| {
                binding.0.watch_dismiss.as_ref().map(|handler| {
                    handler(DismissWatch::Dropdown {
                        popup: popup_id.clone(),
                        activation,
                    })
                })
            })
            .unwrap_or_else(|| Box::pin(ready(false)));
        let _ = bool::from(HostEffect::ShowDropdownPopover {
            element: popup_id.clone(),
        });
        let install_script = DropdownPopupOwner::POPUP_SCRIPT
            .replace("__VMUX_POPUP_RUNTIME__", &String::from(SurfaceRuntime))
            .replace(
                "__VMUX_DropdownPopupOwner::CONNECTION_WATCHER__",
                DropdownPopupOwner::CONNECTION_WATCHER,
            )
            .replace("__VMUX_DROPDOWN_POPUP__", &popup_id);
        let _ = bool::from(HostEffect::RunScript {
            script: install_script,
        });
        listener.set(Some(spawn(async move {
            if watch.await && *context.activation.peek() == activation {
                context.dismiss.call(());
            }
        })));
    });
    use_effect(use_reactive!(|activation| {
        let previous = *registered.peek();
        if previous.is_some_and(|previous| previous != activation) {
            install.call(activation);
        }
    }));
    use_drop(move || {
        if let Some(task) = listener.write().take() {
            task.cancel();
        }
    });
    let duration = crate::motion::Motion::CONTENT_MS;
    let animation = Surface::ENTER;
    let merged = Attributes::from([
        (
            "class",
            format!(
                "invisible fixed left-0 top-0 z-[1000] isolate m-0 origin-top rounded-lg bg-popover shadow-[0_12px_32px_rgba(0,0,0,0.28)] [backdrop-filter:none] [-webkit-backdrop-filter:none] {animation} will-change-opacity"
            ),
        ),
        ("style", format!("--vmux-motion-ms:{duration}ms;")),
    ]) + attributes;
    let align_str = match align {
        DropdownAlign::Start => "start",
        DropdownAlign::End => "end",
    };
    let placement_str = match placement {
        DropdownPlacement::Bottom => "bottom",
        DropdownPlacement::Top => "top",
        DropdownPlacement::Right => "right",
    };
    rsx! {
        div {
            id: owner.to_string(),
            popover: if context.manual { "manual" } else { "auto" },
            "data-vmux-dropdown-popup": "",
            "data-vmux-popup-kind": <&str>::from(Surface::Dropdown),
            "data-vmux-popup-activation": "{activation}",
            "data-vmux-popup-align": align_str,
            "data-vmux-popup-placement": placement_str,
            "data-vmux-popup-match-width": if match_width { "true" } else { "false" },
            "data-vmux-popup-inset": "{horizontal_inset}",
            "data-vmux-popup-gap": "{gap}",
            onmounted: move |_| install.call(*context.activation.peek()),
            onmouseenter: move |_| context.hover_enter.call(()),
            onmouseleave: move |_| context.hover_leave.call(()),
            onclick: move |event| _ = onclick.map(|handler| handler.call(event)),
            ..merged,
            {children}
        }
    }
}

#[component]
fn DropdownKeyboardNavigation(root_id: String) -> Element {
    use_effect(use_reactive!(|root_id| {
        let Ok(root_json) = serde_json::to_string(&root_id) else {
            return;
        };
        let script = DropdownPopupOwner::KEYBOARD_SCRIPT
            .replace("__VMUX_POPUP_RUNTIME__", &String::from(SurfaceRuntime))
            .replace(
                "__VMUX_DropdownPopupOwner::CONNECTION_WATCHER__",
                DropdownPopupOwner::CONNECTION_WATCHER,
            )
            .replace("__VMUX_DROPDOWN_ROOT__", &root_json);
        let _ = bool::from(HostEffect::RunScript { script });
    }));
    rsx! {}
}

#[cfg(test)]
mod tests {
    use super::{DropdownOpenMode, DropdownPopupOwner, DropdownSelector, DropdownTrigger};
    use crate::components::popup::SurfaceRuntime;
    use dioxus::core::{AttributeValue, Mutation};
    use dioxus::prelude::*;
    use dioxus_html::{EventData, SerializedHtmlEventConverter, SerializedMouseData};
    use std::io::Write;
    use std::process::{Command, Stdio};

    struct PlacementProbe;

    impl PlacementProbe {
        fn verify() {
            let runtime = String::from(SurfaceRuntime);
            let keyboard = DropdownPopupOwner::KEYBOARD_SCRIPT
                .replace("__VMUX_POPUP_RUNTIME__", &runtime)
                .replace(
                    "__VMUX_DropdownPopupOwner::CONNECTION_WATCHER__",
                    DropdownPopupOwner::CONNECTION_WATCHER,
                )
                .replace(
                    "__VMUX_DROPDOWN_ROOT__",
                    &serde_json::to_string("test-dropdown-root").unwrap(),
                );
            let mount = DropdownPopupOwner::POPUP_SCRIPT
                .replace("__VMUX_POPUP_RUNTIME__", &runtime)
                .replace(
                    "__VMUX_DropdownPopupOwner::CONNECTION_WATCHER__",
                    DropdownPopupOwner::CONNECTION_WATCHER,
                )
                .replace(
                    "__VMUX_DROPDOWN_POPUP__",
                    &DropdownPopupOwner(0).to_string(),
                );
            let source = serde_json::json!({
                "runtime": runtime,
                "mount": mount,
                "keyboard": keyboard,
            });
            let mut child = Command::new("node")
                .args(["-e", include_str!("dropdown_placement_test.js")])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("Node is required for the dropdown runtime test");
            child
                .stdin
                .take()
                .unwrap()
                .write_all(source.to_string().as_bytes())
                .unwrap();
            let output = child.wait_with_output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    #[test]
    fn dropdown_selection_is_placed_before_paint_and_preserves_fresh_reading_input() {
        PlacementProbe::verify();
    }

    #[component]
    fn HoverSelector() -> Element {
        let mut open = use_signal(|| false);
        rsx! {
            DropdownSelector {
                label: "Branches".to_string(),
                open: open(),
                open_mode: DropdownOpenMode::Hover,
                hover_delay_ms: 0,
                on_open_change: move |next| open.set(next),
                on_dismiss: move |_| open.set(false),
                span { "main" }
            }
        }
    }

    #[test]
    fn hover_opens_immediately_and_the_first_click_keeps_the_menu_open() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(HoverSelector);
        let initial = dom.rebuild_to_vec();
        let trigger = initial
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "aria-expanded",
                    id,
                    ..
                } => Some(*id),
                _ => None,
            })
            .unwrap();
        for (event, expanded) in [("mouseenter", true), ("click", true), ("click", false)] {
            dom.runtime().handle_event(
                event,
                Event::new(
                    EventData::Mouse(SerializedMouseData::default()).into_any(),
                    true,
                ),
                trigger,
            );
            dom.render_immediate_to_vec();
            let html = dioxus_ssr::render(&dom);
            assert!(
                html.contains(&format!("aria-expanded={expanded}"))
                    || html.contains(&format!("aria-expanded=\"{expanded}\"")),
                "after {event}: {html}"
            );
        }
    }

    #[component]
    fn HoverTrigger() -> Element {
        let mut open = use_signal(|| true);
        rsx! {
            DropdownTrigger {
                label: "Branches".to_string(),
                open: open(),
                open_mode: DropdownOpenMode::Hover,
                onclick: move |_| open.set(!open()),
            }
        }
    }

    #[test]
    fn hover_open_trigger_click_toggles_without_waiting_for_mouseleave() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(HoverTrigger);
        let initial = dom.rebuild_to_vec();
        let trigger = initial
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "aria-expanded",
                    id,
                    ..
                } => Some(*id),
                _ => None,
            })
            .expect("dropdown trigger must render");
        for expanded in [false, true] {
            dom.runtime().handle_event(
                "click",
                Event::new(
                    EventData::Mouse(SerializedMouseData::default()).into_any(),
                    true,
                ),
                trigger,
            );
            let changed = dom.render_immediate_to_vec();
            assert!(
                changed.edits.iter().any(|edit| match edit {
                    Mutation::SetAttribute {
                        name: "aria-expanded",
                        value,
                        ..
                    } => match value {
                        AttributeValue::Bool(value) => *value == expanded,
                        AttributeValue::Text(value) => value == &expanded.to_string(),
                        _ => false,
                    },
                    _ => false,
                }),
                "{:?}",
                changed.edits
            );
        }
    }
}
