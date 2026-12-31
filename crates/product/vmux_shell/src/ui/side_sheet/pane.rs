use crate::event::{SideSheetPane, SideSheetSectionRequest};
use dioxus::prelude::*;
use std::cell::Cell;
use std::rc::Rc;
use vmux_ui::animation::Movement;
use vmux_ui::components::icon::Icon;
use vmux_ui::components::motion::Collapsible;
use vmux_ui::components::sheet::{SHEET_SECTION, SheetHeaderChevron};
use vmux_ui::hooks::{Pending, send};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};

use crate::ui::stack::SideSheetStackRow;
use crate::ui::state::LayoutUi;

#[component]
pub(super) fn PaneSection(mut pane: SideSheetPane, index: usize) -> Element {
    let observed = pane
        .stacks
        .iter()
        .find(|stack| stack.is_active)
        .map(|stack| stack.id);
    let selected = Pending::try_from((use_context::<LayoutUi>().selected_stacks, &pane.id))
        .map(|pending| pending.expected)
        .unwrap_or(observed);
    for stack in &mut pane.stacks {
        stack.is_active = selected == Some(stack.id);
    }
    let stack_order: Vec<u64> = pane.stacks.iter().map(|stack| stack.id).collect();
    let previous_order = use_hook(|| Rc::new(Cell::new(None::<Vec<u64>>)));
    let list_id = format!("layout-pane-stacks-{}", pane.id);
    if previous_order
        .replace(Some(stack_order.clone()))
        .is_some_and(|previous| previous != stack_order)
    {
        let _ = bool::from(Movement(&list_id));
    }
    let label = translate_with(
        "layout-stack-number",
        &[("number", TranslationValue::Number((index + 1) as i64))],
    );
    let pane_id = pane.id;
    let expanded = !pane.collapsed;
    let fold_title = if expanded {
        translate("layout-fold-stack")
    } else {
        translate("layout-unfold-stack")
    };
    rsx! {
        div { class: "group {SHEET_SECTION}",
            div {
                class: "flex h-9 items-center rounded-md",
                div { class: "flex min-w-0 flex-1 items-center gap-2 px-2 @max-[12rem]:gap-1 @max-[12rem]:px-1",
                    Icon { class: if pane.is_active {
                            "h-4 w-4 shrink-0 text-foreground"
                        } else {
                            "h-4 w-4 shrink-0 text-muted-foreground/55"
                        },
                        path { d: "M4 6h16M4 12h16M4 18h16" }
                    }
                    span {
                        class: if pane.is_active {
                            "min-w-0 flex-1 text-ui font-semibold text-foreground"
                        } else {
                            "min-w-0 flex-1 text-ui font-medium text-muted-foreground"
                        },
                        "{label}"
                    }
                }
                div { class: "mr-1.5 flex items-center gap-0.5",
                    button {
                        r#type: "button",
                        aria_label: translate("layout-new-stack"),
                        title: translate("layout-new-stack"),
                        class: "flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground opacity-0 transition-[color,background-color,opacity] hover:bg-foreground/[0.08] hover:text-foreground group-hover:opacity-100 focus-visible:opacity-100",
                        onclick: move |_| {
                            let _ = send(&crate::event::SideSheetStackCreateRequest { pane_id });
                        },
                        LineIconView { icon: LineIcon::Plus, class: "h-3.5 w-3.5".to_string() }
                    }
                    SheetHeaderChevron {
                        expanded,
                        label: fold_title,
                        onclick: move |_| {
                            let _ = send(&SideSheetSectionRequest {
                                pane_id,
                                path: "pane".to_string(),
                                expanded: !expanded,
                            });
                        },
                    }
                }
            }
            div { class: "pt-0.5",
                div { class: "flex flex-col gap-0.5",
                    Collapsible { expanded,
                        div { id: "{list_id}", class: "flex flex-col gap-1",
                            for stack in pane.stacks.iter() {
                                SideSheetStackRow { key: "{stack.id}", stack: stack.clone(), pane_id }
                            }
                        }
                    }
                }
            }
        }
    }
}
