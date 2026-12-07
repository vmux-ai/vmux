use dioxus::core::Task;
use dioxus::prelude::*;

use super::{DropdownContext, DropdownOpenMode};
use crate::cn::cn;
use crate::icon::{LineIcon, LineIconView};

#[component]
pub fn DropdownToggleIndicator(open: bool, #[props(default)] always_visible: bool) -> Element {
    let visibility = if always_visible {
        "text-muted-foreground opacity-100"
    } else {
        "text-muted-foreground/60 opacity-0 group-hover:opacity-100 group-focus-visible:opacity-100"
    };
    rsx! {
        span {
            "data-vmux-dropdown-indicator": "",
            "data-state": if open { "open" } else { "closed" },
            class: cn([
                "inline-flex shrink-0 transition-[opacity,transform] data-[state=open]:rotate-180 data-[state=open]:opacity-100",
                visibility,
            ]),
            LineIconView {
                icon: LineIcon::ChevronDown,
                class: "size-3".to_string(),
            }
        }
    }
}

#[component]
pub fn DropdownTrigger(
    label: String,
    open: bool,
    onclick: EventHandler<()>,
    #[props(default)] id: String,
    #[props(default)] aria_describedby: Option<String>,
    #[props(default)] on_primary: Option<EventHandler<()>>,
    #[props(default)] on_hover_open: Option<EventHandler<()>>,
    #[props(default)] on_context_open: Option<EventHandler<()>>,
    #[props(default)] title: String,
    #[props(default)] active: bool,
    #[props(default)] disabled: bool,
    #[props(default)] open_mode: DropdownOpenMode,
    #[props(default = 120)] hover_delay_ms: u32,
    #[props(default)] class: String,
    #[props(default)] label_class: String,
    #[props(default = true)] truncate: bool,
    #[props(default = rsx! {})] leading: Element,
    #[props(default = rsx! {})] trailing: Element,
) -> Element {
    let mut hover_task = use_signal(|| None::<Task>);
    let mut hover_preview = use_signal(|| false);
    let context = try_consume_context::<DropdownContext>();
    use_effect(use_reactive!(|(open, open_mode)| {
        let _ = (open, open_mode);
        if !open {
            hover_preview.set(false);
        }
        if let Some(task) = hover_task.write().take() {
            task.cancel();
        }
    }));
    use_drop(move || {
        if let Some(task) = hover_task.write().take() {
            task.cancel();
        }
    });
    let tone = if active {
        "font-medium text-foreground"
    } else {
        "text-muted-foreground hover:text-foreground"
    };
    let button_id = (!id.is_empty()).then_some(id);
    rsx! {
        button {
            id: button_id,
            aria_describedby,
            r#type: "button",
            "data-vmux-dropdown-trigger": "",
            class: cn([
                "group flex h-7 w-fit max-w-full min-w-0 items-center gap-1.5 rounded-md px-1.5 text-xs transition-colors hover:bg-foreground/[0.05] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/30",
                tone,
                class.as_str(),
            ]),
            title,
            aria_expanded: open,
            disabled,
            oncontextmenu: move |event| {
                if let Some(on_context_open) = on_context_open {
                    event.prevent_default();
                    event.stop_propagation();
                    if let Some(task) = hover_task.write().take() { task.cancel(); }
                    hover_preview.set(false);
                    if let Some(context) = context { context.activate.call(()); }
                    on_context_open.call(());
                }
            },
            onmouseenter: move |_| {
                if open_mode == DropdownOpenMode::Hover
                    && let Some(on_hover_open) = on_hover_open
                {
                    if hover_delay_ms == 0 {
                        if let Some(context) = context {
                            context.activate.call(());
                        }
                        hover_preview.set(true);
                        on_hover_open.call(());
                        return;
                    }
                    if let Some(task) = hover_task.write().take() {
                        task.cancel();
                    }
                    hover_task.set(Some(spawn(async move {
                        crate::platform::Platform::sleep(hover_delay_ms).await;
                        if let Some(context) = context {
                            context.activate.call(());
                        }
                        hover_preview.set(true);
                        on_hover_open.call(());
                    })));
                }
            },
            onmouseleave: move |_| {
                if open_mode == DropdownOpenMode::Hover
                    && let Some(task) = hover_task.write().take() {
                        task.cancel();
                    }
            },
            onclick: move |_| {
                if let Some(on_primary) = on_primary {
                    if let Some(task) = hover_task.write().take() { task.cancel(); }
                    hover_preview.set(false);
                    on_primary.call(());
                    return;
                }
                if open_mode == DropdownOpenMode::Hover
                    && let Some(task) = hover_task.write().take() {
                        task.cancel();
                }
                if open && *hover_preview.peek() {
                    hover_preview.set(false);
                    return;
                }
                hover_preview.set(false);
                if !open && let Some(context) = context {
                    context.activate.call(());
                }
                onclick.call(());
            },
            {leading}
            span { class: cn([if truncate { "min-w-0 truncate" } else { "shrink-0 whitespace-nowrap" }, label_class.as_str()]), "{label}" }
            {trailing}
        }
    }
}
