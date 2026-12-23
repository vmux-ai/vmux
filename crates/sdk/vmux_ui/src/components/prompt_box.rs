use crate::cn::cn;
use crate::components::button::IconButton;
use crate::components::popup::Dismissal;
use crate::icon::LineIcon;
use crate::primitives::Attributes;
use dioxus::prelude::*;

const PROMPT_BOX_ROOT: &str = "vmux-prompt-box relative z-20 flex items-center rounded-2xl bg-popover p-1.5 shadow-[0_2px_12px_rgb(0_0_0/0.05),0_0_0_1px_var(--control-border)] transition-[background-color,box-shadow] duration-150 focus-within:shadow-[0_4px_20px_rgb(0_0_0/0.08),0_0_0_1px_var(--control-border-hover)] dark:bg-card/90 dark:shadow-[0_4px_18px_rgb(0_0_0/0.32),0_0_0_1px_var(--control-border)]";
const PROMPT_POPUP_ROOT: &str = "vmux-prompt-popup absolute left-0 z-20 max-h-80 w-full overflow-x-hidden overflow-y-auto rounded-2xl border border-border/80 bg-popover shadow-xl";

const PROMPT_POPUP_HEADER: &str =
    "pointer-events-none sticky top-0 z-10 flex items-center justify-end px-1.5 pt-1.5 pb-1";
const PROMPT_POPUP_HEADING: &str = "mr-auto truncate px-2 text-ui-xxs font-medium uppercase tracking-[0.12em] text-muted-foreground/70";

pub const PROMPT_MENU_ROW: &str = "flex w-full min-h-9 cursor-pointer items-center gap-2.5 rounded-xl px-2.5 py-1.5 text-left text-sm transition-colors duration-75";
pub const PROMPT_MENU_ROW_IDLE: &str =
    "text-foreground-secondary hover:bg-foreground/[0.05] hover:text-foreground";
pub const PROMPT_MENU_INDENT: &str = "pl-8";

pub struct PromptMenuRow {
    at_cursor: bool,
}

impl PromptMenuRow {
    const CURSOR: &'static str = "bg-foreground/[0.09] text-foreground";

    pub fn class(at_cursor: bool) -> String {
        Self { at_cursor }.classes()
    }

    fn classes(self) -> String {
        match self.at_cursor {
            true => cn([PROMPT_MENU_ROW, Self::CURSOR]),
            false => cn([PROMPT_MENU_ROW, PROMPT_MENU_ROW_IDLE]),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum PromptPopupPlacement {
    #[default]
    Upward,
    Downward,
    Inline,
}

#[component]
pub fn PromptBox(
    #[props(default = true)] glass: bool,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let class = if glass { PROMPT_BOX_ROOT } else { "" };
    let merged = Attributes::new()
        .class(class)
        .attr("data-slot", "prompt-box")
        .merge(attributes);
    rsx! {
        div { ..merged,
            {children}
        }
    }
}

#[component]
pub fn PromptPopup(
    #[props(default)] placement: PromptPopupPlacement,
    #[props(default)] heading: Option<String>,
    #[props(default)] on_dismiss: Option<EventHandler<()>>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let root = PROMPT_POPUP_ROOT;
    Dismissal::use_listener(
        on_dismiss.is_some(),
        EventHandler::new(move |()| {
            if let Some(on_dismiss) = on_dismiss {
                on_dismiss.call(());
            }
        }),
    );
    let class = match placement {
        PromptPopupPlacement::Upward => cn([root, "bottom-full mb-2"]),
        PromptPopupPlacement::Downward => cn([root, "top-full mt-2"]),
        PromptPopupPlacement::Inline => String::new(),
    };
    let merged = Attributes::new()
        .class(class)
        .attr("data-slot", "prompt-popup")
        .merge(attributes);
    let header_class = cn([
        PROMPT_POPUP_HEADER,
        if heading.is_some() { "bg-popover" } else { "" },
    ]);
    let has_header = heading.is_some();
    let inline = placement == PromptPopupPlacement::Inline;
    let body_class = if has_header {
        "flex flex-col gap-0.5 px-1.5 pb-1.5"
    } else {
        "flex flex-col gap-0.5 p-1.5"
    };
    rsx! {
        if let Some(on_dismiss) = on_dismiss {
            div {
                class: "fixed inset-0 z-10",
                onmousedown: move |event: MouseEvent| {
                    event.prevent_default();
                    on_dismiss.call(());
                },
            }
        }
        div { ..merged,
            if has_header {
                div { class: "{header_class}",
                    if let Some(heading) = heading {
                        span { class: PROMPT_POPUP_HEADING, "{heading}" }
                    }
                    if let Some(on_dismiss) = on_dismiss {
                        IconButton {
                            class: "pointer-events-auto rounded-lg bg-foreground/[0.06] hover:bg-foreground/[0.1]",
                            label: crate::i18n::translate("common-close"),
                            icon: LineIcon::X,
                            onmousedown: move |event: MouseEvent| event.prevent_default(),
                            onclick: move |_| on_dismiss.call(()),
                        }
                    }
                }
            }
            if inline {
                {children}
            } else {
                div { class: "{body_class}", {children} }
            }
        }
    }
}
