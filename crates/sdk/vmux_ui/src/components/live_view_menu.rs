use dioxus::prelude::*;

use crate::cn::cn;
use crate::components::prompt_box::{PromptMenuRow, PromptPopup, PromptPopupPlacement};
use crate::i18n::translate;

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
        ("all", toggle_all_label, any_live, toggle_all_next),
        (
            "terminal",
            translate("composer-live-view-terminal"),
            terminal,
            (!terminal, editor, browser),
        ),
        (
            "editor",
            translate("composer-live-view-editor"),
            editor,
            (terminal, !editor, browser),
        ),
        (
            "browser",
            translate("composer-live-view-browser"),
            browser,
            (terminal, editor, !browser),
        ),
    ];
    rsx! {
        PromptPopup { placement, heading: translate("composer-live-view-title"), on_dismiss,
            for (index, (key, label, active, next)) in rows.into_iter().enumerate() {
                LiveViewOption {
                    key: "live-view-{key}",
                    label,
                    active,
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
    at_cursor: bool,
    on_hover: EventHandler<()>,
    on_toggle: EventHandler<()>,
) -> Element {
    let text = match active {
        true => "text-foreground",
        false => "text-foreground/75 hover:text-foreground",
    };
    let row_class = PromptMenuRow::class(at_cursor);
    rsx! {
        button {
            class: cn([row_class.as_str(), text]),
            onmousedown: move |event| event.prevent_default(),
            onmouseenter: move |_| on_hover.call(()),
            onclick: move |_| on_toggle.call(()),
            span { class: "min-w-0 flex-1 truncate", "{label}" }
            if active {
                svg {
                    class: "h-3.5 w-3.5 shrink-0 text-success",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "2.2",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    path { d: "m5 12 4 4L19 6" }
                }
            }
        }
    }
}
