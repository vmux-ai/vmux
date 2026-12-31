use std::collections::HashMap;

use dioxus::html::geometry::ClientPoint;
use dioxus::prelude::*;
use vmux_api::FileDirEntry;

use crate::cn::cn;
use crate::file_icon::TypeIcon;
use crate::focus::FocusClaim;
use crate::platform::Platform;
use crate::transport::HostEffect;

#[component]
pub fn DirectoryNavigator(
    path: String,
    parent_entries: Vec<FileDirEntry>,
    entries: Vec<FileDirEntry>,
    children: Option<Vec<FileDirEntry>>,
    selected: usize,
    thumbs: HashMap<String, String>,
    preview: Element,
    on_select: EventHandler<(usize, FileDirEntry)>,
    on_ascend: EventHandler<String>,
    on_descend: EventHandler<String>,
    on_open: EventHandler<FileDirEntry>,
    on_next: EventHandler<()>,
    on_previous: EventHandler<()>,
    on_activate: EventHandler<()>,
    on_parent: EventHandler<()>,
    on_toggle_hidden: EventHandler<()>,
) -> Element {
    let keys = DirectoryKeys {
        on_next,
        on_previous,
        on_activate,
        on_parent,
        on_toggle_hidden,
    };
    let mut pending = use_signal(|| Option::<PendingOpen>::None);
    let mut take_open = move |at: ClientPoint| -> bool {
        let current = (*pending.peek()).clone();
        let Some(current) = current else {
            return false;
        };
        let claimed = (0..DOUBLE_CLICK_MS)
            .contains(&i64::from(Platform::Now).saturating_sub(current.at))
            && (at.x - current.origin.0).abs() <= DOUBLE_CLICK_SLOP_PX
            && (at.y - current.origin.1).abs() <= DOUBLE_CLICK_SLOP_PX;
        if !claimed {
            return false;
        }
        pending.set(None);
        on_open.call(current.entry);
        true
    };
    let current_name = path
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_string();
    let parent_identity = path
        .rsplit_once('/')
        .map(|(parent, _)| parent)
        .unwrap_or("/")
        .to_string();
    let child_identity = entries
        .get(selected)
        .map(|entry| entry.path.clone())
        .unwrap_or_default();
    let mut selected_row = use_signal(|| selected);
    if *selected_row.peek() != selected {
        selected_row.set(selected);
    }
    crate::hooks::use_selector(
        move || *selected_row.read(),
        |index| format!("dir-row-{index}"),
    );
    use_effect(move || {
        let _ = bool::from(HostEffect::ScrollIntoView {
            element: format!("dir-row-{selected}"),
        });
    });

    rsx! {
        div {
            id: DirectoryKeys::ELEMENT_ID,
            tabindex: "-1",
            autofocus: true,
            class: "grid min-h-0 flex-1 grid-cols-1 gap-3 px-2.5 py-2.5 font-sans outline-none sm:grid-cols-[minmax(10rem,16rem)_minmax(0,1fr)] sm:gap-4 sm:px-3 sm:py-3 md:grid-cols-[minmax(8rem,13rem)_minmax(10rem,16rem)_minmax(0,1fr)] lg:grid-cols-[minmax(8rem,14rem)_minmax(10rem,18rem)_minmax(12rem,1fr)]",
            onmousedown: move |_| <()>::from(FocusClaim::from(DirectoryKeys::ELEMENT_ID)),
            onclick: move |event: Event<MouseData>| {
                take_open(event.client_coordinates());
            },
            onkeydown: move |event: KeyboardEvent| {
                let modifiers = event.modifiers();
                if modifiers.ctrl() || modifiers.meta() || modifiers.alt() {
                    return;
                }
                let handler = match event.key().to_string().as_str() {
                    "j" | "ArrowDown" => keys.on_next,
                    "k" | "ArrowUp" => keys.on_previous,
                    "l" | "ArrowRight" | "Enter" => keys.on_activate,
                    "h" | "ArrowLeft" => keys.on_parent,
                    "." => keys.on_toggle_hidden,
                    _ => return,
                };
                event.prevent_default();
                event.stop_propagation();
                handler.call(());
            },

            DirectoryColumn { identity: parent_identity, visibility: "hidden md:block".to_string(),
                for entry in parent_entries {
                    {
                        let row = entry.clone();
                        let target = entry.path.clone();
                        rsx! {
                            div {
                                key: "{entry.path}",
                                class: String::from(DirectoryRowStyle {
                                    selected: entry.name == current_name,
                                    parent: true,
                                }),
                                title: "{entry.path}",
                                onclick: move |event: Event<MouseData>| {
                                    event.stop_propagation();
                                    let at = event.client_coordinates();
                                    if !take_open(at) {
                                        on_ascend.call(target.clone());
                                        pending.set(Some(PendingOpen {
                                            entry: row.clone(),
                                            at: i64::from(Platform::Now),
                                            origin: (at.x, at.y),
                                        }));
                                    }
                                },
                                DirectoryEntryVisual { entry: entry.clone(), thumb: None }
                                span { class: "truncate text-[13px]", "{entry.name}" }
                            }
                        }
                    }
                }
            }

            DirectoryColumn { identity: path.clone(),
                for (index, entry) in entries.into_iter().enumerate() {
                    {
                        let row = entry.clone();
                        let opened = entry.clone();
                        rsx! {
                            div {
                                key: "{entry.path}",
                                id: "dir-row-{index}",
                                class: String::from(DirectoryRowStyle {
                                    selected: index == selected,
                                    parent: false,
                                }),
                                title: "{entry.path}",
                                onclick: move |event: Event<MouseData>| {
                                    event.stop_propagation();
                                    if !take_open(event.client_coordinates()) {
                                        on_select.call((index, row.clone()));
                                    }
                                },
                                ondoubleclick: move |_| on_open.call(opened.clone()),
                                DirectoryEntryVisual { entry: entry.clone(), thumb: thumbs.get(&entry.path).cloned() }
                                span { class: "truncate text-[13px]", "{entry.name}" }
                            }
                        }
                    }
                }
            }

            if let Some(children) = children {
                DirectoryColumn { identity: child_identity.clone(), visibility: "hidden sm:block".to_string(),
                    for entry in children {
                        {
                            let row = entry.clone();
                            let target = entry.path.clone();
                            rsx! {
                                div {
                                    key: "{entry.path}",
                                    class: String::from(DirectoryRowStyle {
                                        selected: false,
                                        parent: false,
                                    }),
                                    title: "{entry.path}",
                                    onclick: move |event: Event<MouseData>| {
                                        event.stop_propagation();
                                        let at = event.client_coordinates();
                                        if !take_open(at) {
                                            on_descend.call(target.clone());
                                            pending.set(Some(PendingOpen {
                                                entry: row.clone(),
                                                at: i64::from(Platform::Now),
                                                origin: (at.x, at.y),
                                            }));
                                        }
                                    },
                                    DirectoryEntryVisual { entry: entry.clone(), thumb: None }
                                    span { class: "truncate text-[13px]", "{entry.name}" }
                                }
                            }
                        }
                    }
                }
            } else {
                DirectoryColumn { identity: child_identity, preview: true, visibility: "hidden sm:flex".to_string(),
                    {preview}
                }
            }
        }
    }
}

#[component]
fn DirectoryColumn(
    identity: String,
    #[props(default)] preview: bool,
    #[props(default)] visibility: String,
    children: Element,
) -> Element {
    let base = if preview {
        "animate-[dx-fade-in_140ms_ease-out_both] motion-reduce:animate-none min-h-0 items-center justify-center overflow-auto px-3 py-2"
    } else {
        "animate-[dx-fade-in_140ms_ease-out_both] motion-reduce:animate-none min-h-0 overflow-y-auto py-1"
    };
    let class = if visibility.is_empty() {
        if preview {
            cn(["flex", base])
        } else {
            base.to_string()
        }
    } else {
        cn([visibility.as_str(), base])
    };
    rsx! { for identity in [identity] { div { key: "{identity}", "data-vmux-directory-column": identity.clone(), class: class.clone(), {children.clone()} } } }
}

#[derive(Clone, Copy)]
pub struct DirectoryKeys {
    pub on_next: EventHandler<()>,
    pub on_previous: EventHandler<()>,
    pub on_activate: EventHandler<()>,
    pub on_parent: EventHandler<()>,
    pub on_toggle_hidden: EventHandler<()>,
}

impl DirectoryKeys {
    pub const ELEMENT_ID: &'static str = "directory-navigator";
}

const DIRECTORY_ROW_CLASS: &str = "relative flex h-8 min-w-0 cursor-default items-center gap-2 rounded-lg px-2.5 outline-none transition-colors duration-150";
const DOUBLE_CLICK_MS: i64 = 500;
const DOUBLE_CLICK_SLOP_PX: f64 = 6.0;

struct DirectoryRowStyle {
    selected: bool,
    parent: bool,
}

impl From<DirectoryRowStyle> for String {
    fn from(style: DirectoryRowStyle) -> Self {
        let tone = match (style.parent, style.selected) {
            (false, true) => {
                "[--directory-tint:18%] bg-[linear-gradient(110deg,color-mix(in_oklab,var(--primary-action-start)_var(--directory-tint),transparent),color-mix(in_oklab,var(--primary-action-middle)_var(--directory-tint),transparent),color-mix(in_oklab,var(--primary-action-end)_var(--directory-tint),transparent))] text-foreground"
            }
            (false, false) => {
                "text-foreground/80 hover:bg-foreground/[0.035] hover:text-foreground"
            }
            (true, true) => {
                "[--directory-tint:9%] bg-[linear-gradient(110deg,color-mix(in_oklab,var(--primary-action-start)_var(--directory-tint),transparent),color-mix(in_oklab,var(--primary-action-middle)_var(--directory-tint),transparent),color-mix(in_oklab,var(--primary-action-end)_var(--directory-tint),transparent))] text-foreground/80"
            }
            (true, false) => {
                "text-foreground/45 hover:bg-foreground/[0.035] hover:text-foreground/80"
            }
        };
        cn([DIRECTORY_ROW_CLASS, tone])
    }
}

#[component]
pub fn DirectoryEntryVisual(entry: FileDirEntry, thumb: Option<String>) -> Element {
    if let Some(url) = thumb {
        return rsx! {
            img { src: "{url}", class: "h-5 w-5 shrink-0 rounded object-cover ring-1 ring-border" }
        };
    }
    rsx! {
        TypeIcon { path: entry.path, is_dir: entry.is_dir, class: "h-5 w-5 shrink-0 opacity-80" }
    }
}

#[derive(Clone, PartialEq)]
struct PendingOpen {
    entry: FileDirEntry,
    at: i64,
    origin: (f64, f64),
}
