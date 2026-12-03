use dioxus::core::{Task, current_scope_id};
use dioxus::prelude::*;

use crate::components::dropdown::Dropdown;
use crate::components::page::PageToolbarRow;
use crate::components::tooltip::Tooltip;
use crate::icon::{LineIcon, LineIconView};
use crate::platform::Platform;

#[component]
pub fn ManagerSearchRow(children: Element) -> Element {
    rsx! { PageToolbarRow { class: "relative w-full min-h-11 px-2 py-2".to_string(), {children} } }
}

#[component]
pub fn ManagerSearch(
    value: String,
    placeholder: String,
    #[props(default)] id: Option<String>,
    #[props(default)] autofocus: bool,
    #[props(default)] onsearch: Option<EventHandler<String>>,
    #[props(default)] ondebounced: Option<EventHandler<String>>,
    #[props(default = 150)] debounce_ms: u32,
    onkeydown: Option<EventHandler<KeyboardEvent>>,
    #[props(default = rsx! {})] prefix: Element,
    #[props(default = rsx! {})] suffix: Element,
) -> Element {
    let mut draft = use_signal(|| value.clone());
    let mut pending = use_signal(|| None::<Task>);
    let generated_id = use_hook(|| format!("vmux-manager-search-input-{}", current_scope_id().0));
    let id = id.unwrap_or(generated_id);
    use_effect(use_reactive!(|value| {
        if *draft.peek() != value {
            draft.set(value);
        }
    }));
    use_drop(move || {
        if let Some(task) = pending.write().take() {
            task.cancel();
        }
    });
    let class = "group/manager-search relative z-30 flex h-7 min-w-0 flex-1 items-center gap-1.5 rounded-md px-1 transition-colors duration-100 hover:bg-foreground/[0.025] focus-within:bg-foreground/[0.045] motion-reduce:transition-none";
    let input_class = "h-full w-full min-w-0 flex-1 bg-transparent text-ui text-foreground outline-none placeholder:text-muted-foreground/55";
    rsx! {
        div { class, "data-vmux-search-active": if draft().is_empty() { "false" } else { "true" },
            label { r#for: id.clone(), class: "flex h-full shrink-0 cursor-text items-center",
                LineIconView {
                    icon: LineIcon::Search,
                    class: "size-3.5 shrink-0 text-muted-foreground/70 transition-colors duration-100 group-focus-within/manager-search:text-foreground",
                }
            }
            {prefix}
            label { r#for: id.clone(), class: "flex h-full min-w-0 flex-1 cursor-text items-center",
                input {
                    id,
                    r#type: "search",
                    class: input_class,
                    aria_label: placeholder.clone(),
                    placeholder,
                    value: draft(),
                    autofocus,
                    autocomplete: "off",
                    spellcheck: "false",
                    oninput: move |event: FormEvent| {
                        let query = event.value();
                        draft.set(query.clone());
                        if let Some(handler) = onsearch {
                            handler.call(query.clone());
                        }
                        if let Some(task) = pending.write().take() {
                            task.cancel();
                        }
                        let Some(handler) = ondebounced else {
                            return;
                        };
                        if debounce_ms == 0 {
                            handler.call(query);
                            return;
                        }
                        pending.set(Some(spawn(async move {
                            Platform::sleep(debounce_ms).await;
                            handler.call(query);
                        })));
                    },
                    onkeydown: move |event| {
                        event.stop_propagation();
                        if let Some(handler) = &onkeydown {
                            handler.call(event);
                        }
                    },
                }
            }
            {suffix}
        }
    }
}

#[component]
pub fn ManagerIconButton(
    label: String,
    #[props(default)] active: bool,
    #[props(default)] disabled: bool,
    onclick: EventHandler<MouseEvent>,
    children: Element,
) -> Element {
    let class = if active {
        "flex size-6 shrink-0 items-center justify-center rounded-md text-primary"
    } else {
        "flex size-6 shrink-0 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground"
    };
    rsx! {
        Tooltip { label: label.clone(),
            button {
                r#type: "button",
                class,
                aria_label: label,
                aria_pressed: active,
                disabled,
                onclick: move |event| onclick.call(event),
                {children}
            }
        }
    }
}

#[component]
pub fn ManagerAddButton(
    label: String,
    #[props(default = LineIcon::Plus)] icon: LineIcon,
    #[props(default)] active: bool,
    #[props(default)] disabled: bool,
    onclick: EventHandler<MouseEvent>,
) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "vmux-primary-action flex h-7 shrink-0 items-center gap-1.5 rounded-md px-2.5 text-[11px] font-medium transition-opacity disabled:pointer-events-none disabled:opacity-40",
            aria_label: label.clone(),
            aria_pressed: active,
            disabled,
            onclick: move |event| onclick.call(event),
            LineIconView { icon, class: "size-3.5" }
            span { "{label}" }
        }
    }
}

#[component]
pub fn ManagerExpandableSearch(
    open: bool,
    active: bool,
    label: String,
    ontoggle: EventHandler<()>,
    ondismiss: EventHandler<()>,
    children: Element,
) -> Element {
    let root_id = format!("vmux-manager-search-{}", current_scope_id().0);
    let duration = crate::motion::Motion::CONTENT_MS;
    let class = if open {
        "relative z-[100] h-7 w-[min(28rem,45vw)] shrink-0"
    } else {
        "relative z-auto h-7 w-7 shrink-0"
    };
    rsx! {
        Dropdown {
            open,
            class: class.to_string(),
            keyboard_navigation: true,
            on_dismiss: move |_| ondismiss.call(()),
            div {
                id: root_id.clone(),
                class: "h-7 w-full",
                "data-vmux-search-open": if open { "true" } else { "false" },
                if open {
                    ManagerSearchDismiss {
                        root_id: root_id.clone(),
                        ondismiss: move |_| ondismiss.call(()),
                    }
                    div { style: "--vmux-motion-ms:{duration}ms;", class: "relative h-7 w-full animate-[dx-fade-in_var(--vmux-motion-ms)_ease-out_forwards] motion-reduce:animate-none", {children} }
                } else {
                    ManagerIconButton {
                        label,
                        active,
                        onclick: move |_| ontoggle.call(()),
                        LineIconView { icon: LineIcon::Search, class: "size-3.5".to_string() }
                    }
                }
            }
        }
    }
}

#[component]
fn ManagerSearchDismiss(root_id: String, ondismiss: EventHandler<()>) -> Element {
    use_future(move || {
        let script = format!(
            r#"
const root = document.getElementById({root_id:?});
if (!root) {{
  dioxus.send(false);
}} else {{
  const entries = globalThis.__vmuxManagerSearchEntries ??= new Map();
  entries.get(root.id)?.();
  let active = true;
  const cleanup = () => {{
    if (!active) return;
    active = false;
    observer.disconnect();
    document.removeEventListener('pointerdown', pointerdown, true);
    document.removeEventListener('keydown', keydown, true);
    window.removeEventListener('blur', dismiss, true);
    if (entries.get(root.id) === cleanup) entries.delete(root.id);
  }};
  const dismiss = () => {{
    if (!active) return;
    cleanup();
    dioxus.send(true);
  }};
  const pointerdown = event => {{
    if (event.composedPath().includes(root)) return;
    dismiss();
  }};
  const keydown = event => {{
    if (event.key !== 'Escape') return;
    event.preventDefault();
    event.stopPropagation();
    dismiss();
  }};
  const observer = new MutationObserver(() => {{
    if (root.isConnected && root.getAttribute('data-vmux-search-open') === 'true') return;
    cleanup();
  }});
  entries.set(root.id, cleanup);
  observer.observe(document, {{
    childList: true,
    subtree: true,
    attributes: true,
    attributeFilter: ['data-vmux-search-open'],
  }});
  document.addEventListener('pointerdown', pointerdown, true);
  document.addEventListener('keydown', keydown, true);
  window.addEventListener('blur', dismiss, true);
}}
"#
        );
        async move {
            let mut eval = document::eval(&script);
            if eval.recv::<bool>().await.is_ok_and(|dismiss| dismiss) {
                ondismiss.call(());
            }
        }
    });
    rsx! {}
}

#[component]
pub fn ManagerSearchAction(
    value: String,
    placeholder: String,
    onsearch: EventHandler<String>,
    #[props(default)] label: String,
    #[props(default)] active: bool,
    #[props(default)] onkeydown: Option<EventHandler<KeyboardEvent>>,
    #[props(default = rsx! {})] prefix: Element,
    #[props(default = rsx! {})] suffix: Element,
) -> Element {
    let mut open = use_signal(|| false);
    let label = if label.is_empty() {
        placeholder.clone()
    } else {
        label
    };
    rsx! {
        ManagerExpandableSearch {
            open: open(),
            active: active || !value.is_empty(),
            label,
            ontoggle: move |_| open.set(!open()),
            ondismiss: move |_| open.set(false),
            ManagerSearch {
                value,
                placeholder,
                autofocus: true,
                onsearch,
                onkeydown,
                prefix,
                suffix,
            }
        }
    }
}
