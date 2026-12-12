use crate::cn::cn;
use crate::i18n::translate;
use dioxus::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PropertyEntry {
    pub key: String,
    pub label: String,
    pub value: String,
    pub monospace: bool,
}

#[component]
pub fn PropertyGrid(
    entries: Vec<PropertyEntry>,
    #[props(default)] title: String,
    #[props(default)] class: String,
) -> Element {
    rsx! {
        section {
            "data-vmux-property-grid": "",
            class: cn(["overflow-hidden rounded-lg bg-card ring-1 ring-border-subtle", class.as_str()]),
            if !title.is_empty() {
                header { class: "border-b border-border-subtle px-3 py-2 text-ui-xs font-semibold text-foreground",
                    "{title}"
                }
            }
            if entries.is_empty() {
                div { class: "px-3 py-6 text-center text-ui-xs text-muted-foreground",
                    {translate("property-grid-empty")}
                }
            } else {
                dl { class: "divide-y divide-border-subtle text-ui-xs",
                    for entry in entries {
                        div {
                            key: "prop-{entry.key}",
                            class: "grid grid-cols-[minmax(8rem,35%)_1fr] items-baseline gap-3 px-3 py-2",
                            dt { class: "truncate font-medium text-muted-foreground", "{entry.label}" }
                            dd {
                                class: if entry.monospace {
                                    "min-w-0 truncate font-mono text-foreground"
                                } else {
                                    "min-w-0 truncate text-foreground"
                                },
                                "{entry.value}"
                            }
                        }
                    }
                }
            }
        }
    }
}
