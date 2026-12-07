use crate::cn::cn;
use crate::components::dropdown::{DropdownOption, DropdownSelector};
use crate::i18n::translate;
use dioxus::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectOptionItem {
    pub value: String,
    pub label: String,
    pub secondary: Option<String>,
    pub disabled: bool,
}

impl SelectOptionItem {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            secondary: None,
            disabled: false,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum SelectSize {
    Sm,
    #[default]
    Md,
}

impl SelectSize {
    fn class(self) -> &'static str {
        match self {
            Self::Sm => "h-7 px-2.5 text-xs",
            Self::Md => "h-8 px-2.5 text-ui",
        }
    }
}

#[component]
pub fn SelectField(
    items: Vec<SelectOptionItem>,
    value: Option<String>,
    onselect: EventHandler<String>,
    #[props(default)] id: String,
    #[props(default)] aria_describedby: Option<String>,
    #[props(default)] placeholder: String,
    #[props(default)] size: SelectSize,
    #[props(default)] disabled: bool,
    #[props(default)] invalid: bool,
    #[props(default)] class: String,
) -> Element {
    let mut open = use_signal(|| false);
    let selected = value.unwrap_or_default();
    let empty = items.is_empty();
    let fallback_placeholder = if placeholder.is_empty() {
        translate("common-select")
    } else {
        placeholder
    };
    let label = items
        .iter()
        .find(|item| item.value == selected)
        .map(|item| item.label.clone())
        .unwrap_or(fallback_placeholder);
    let disabled = disabled || empty;
    let border = if invalid {
        "border-destructive ring-2 ring-destructive/20"
    } else {
        "border-control-border hover:border-control-border-hover focus-visible:border-control-border-focus focus-visible:ring-2 focus-visible:ring-ring/25"
    };
    let trigger_class = cn([
        "w-full min-w-28 justify-between border bg-control-bg text-foreground shadow-[0_1px_2px_rgba(0,0,0,0.04)] hover:bg-control-bg-hover",
        size.class(),
        border,
        class.as_str(),
    ]);
    rsx! {
        DropdownSelector {
            id,
            aria_describedby,
            label,
            open: open(),
            active: !selected.is_empty(),
            disabled,
            always_show_indicator: true,
            class: "min-w-0".to_string(),
            trigger_class,
            popup_class: "max-h-80 min-w-40 overflow-y-auto p-1".to_string(),
            on_open_change: move |next| open.set(next),
            on_dismiss: move |_| open.set(false),
            for item in items {
                {
                    let item_selected = item.value == selected;
                    let item_disabled = item.disabled;
                    let item_value = item.value.clone();
                    rsx! {
                        DropdownOption {
                            key: "{item.value}",
                            label: item.label,
                            secondary: item.secondary.unwrap_or_default(),
                            selected: item_selected,
                            disabled: item_disabled,
                            onclick: move |_| {
                                if !item_disabled {
                                    open.set(false);
                                    onselect.call(item_value.clone());
                                }
                            },
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn DemoSelectField() -> Element {
        rsx! {
            SelectField {
                id: "theme-select".to_string(),
                value: None,
                items: vec![
                    SelectOptionItem::new("light", "Light"),
                    SelectOptionItem::new("dark", "Dark"),
                ],
                onselect: move |_| {},
            }
        }
    }

    #[test]
    fn select_field_forwards_id_and_uses_localized_placeholder() {
        let mut dom = VirtualDom::new(DemoSelectField);
        dom.rebuild_in_place();
        dom.render_immediate_to_vec();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("id=\"theme-select\""), "{html}");
        assert!(html.contains("data-vmux-dropdown-indicator"), "{html}");
        assert!(html.contains(&translate("common-select")), "{html}");
    }
}
