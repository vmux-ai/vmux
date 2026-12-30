use dioxus::prelude::*;

use crate::cn::cn;
use crate::components::prompt_box::{PromptMenuRow, PromptPopup, PromptPopupPlacement};
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};

#[component]
pub fn LiveViewMenu(
    #[props(default)] placement: PromptPopupPlacement,
    terminal: bool,
    editor: bool,
    browser: bool,
    #[props(default)] cursor: usize,
    #[props(default)] on_hover: Option<EventHandler<usize>>,
    on_change: EventHandler<(bool, bool, bool)>,
    #[props(default)] on_dismiss: Option<EventHandler<()>>,
) -> Element {
    let any_live = terminal || editor || browser;
    let toggle_all_label = if any_live {
        translate("composer-live-view-all-off")
    } else {
        translate("composer-live-view-all-on")
    };
    let toggle_all_next = (!any_live, !any_live, !any_live);
    let rows = [
        ("all", toggle_all_label, any_live, toggle_all_next, false),
        (
            "terminal",
            translate("composer-live-view-terminal"),
            terminal,
            (!terminal, editor, browser),
            true,
        ),
        (
            "editor",
            translate("composer-live-view-editor"),
            editor,
            (terminal, !editor, browser),
            true,
        ),
        (
            "browser",
            translate("composer-live-view-browser"),
            browser,
            (terminal, editor, !browser),
            true,
        ),
    ];
    rsx! {
        PromptPopup { placement, heading: translate("composer-live-view-title"), on_dismiss,
            for (index, (key, label, active, next, show_switch)) in rows.into_iter().enumerate() {
                LiveViewOption {
                    key: "live-view-{key}",
                    label,
                    active,
                    show_switch,
                    at_cursor: cursor == index,
                    on_hover: move |()| {
                        if let Some(hover) = on_hover {
                            hover.call(index);
                        }
                    },
                    on_toggle: move |()| on_change.call(next),
                }
            }
        }
    }
}

#[component]
fn LiveViewOption(
    label: String,
    active: bool,
    show_switch: bool,
    at_cursor: bool,
    on_hover: EventHandler<()>,
    on_toggle: EventHandler<()>,
) -> Element {
    let text = match active {
        true => "text-foreground",
        false => "text-foreground-secondary hover:text-foreground",
    };
    let row_class = String::from(PromptMenuRow { at_cursor });
    let track_class = if active {
        "relative inline-flex h-4 w-7 shrink-0 items-center rounded-full bg-primary p-0.5 transition-colors"
    } else {
        "relative inline-flex h-4 w-7 shrink-0 items-center rounded-full bg-surface-active p-0.5 ring-1 ring-inset ring-border transition-colors"
    };
    let thumb_class = if active {
        "block size-3 translate-x-3 rounded-full bg-primary-foreground shadow-xs transition-transform"
    } else {
        "block size-3 translate-x-0 rounded-full bg-popover shadow-xs transition-transform"
    };
    rsx! {
        button {
            r#type: "button",
            role: if show_switch { "menuitemcheckbox" } else { "menuitem" },
            aria_checked: show_switch.then_some(if active { "true" } else { "false" }),
            class: cn([row_class.as_str(), text]),
            onmousedown: move |event| event.prevent_default(),
            onmouseenter: move |_| on_hover.call(()),
            onclick: move |_| on_toggle.call(()),
            span { class: "min-w-0 flex-1 truncate", "{label}" }
            if show_switch {
                span { class: "{track_class}", aria_hidden: "true",
                    span { class: "{thumb_class}" }
                }
            } else if active {
                LineIconView { icon: LineIcon::Check, class: "h-3.5 w-3.5 shrink-0 text-success".to_string() }
            }
        }
    }
}
