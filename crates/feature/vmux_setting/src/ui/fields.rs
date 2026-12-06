#![allow(non_snake_case)]

use crate::event::CheckForUpdatesEvent;
use crate::state::{
    SettingsBindingRow, SettingsRenderField, SettingsRenderFieldId, SettingsRenderFieldKind,
    SettingsRenderItem, SettingsRenderItemId,
};
use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use super::SettingsRenderCatalog;
use super::controls::{
    ChordEditor, IntInput, Kbd, NumberInput, SelectInput, TextInput, ThemePresetPicker, Toggle,
};

#[component]
pub(super) fn RenderFields(
    fields: Vec<SettingsRenderFieldId>,
    catalog: SettingsRenderCatalog,
) -> Element {
    rsx! {
        div { class: "flex flex-col divide-y divide-border",
            for field_id in fields {
                if let Some(field) = catalog.field(field_id) {
                    FieldView {
                        key: "{field.path}",
                        field,
                        catalog: catalog.clone(),
                    }
                }
            }
        }
    }
}

#[component]
fn FieldView(field: SettingsRenderField, catalog: SettingsRenderCatalog) -> Element {
    let SettingsRenderField {
        path,
        label,
        hint,
        kind,
    } = field;
    match kind {
        SettingsRenderFieldKind::Toggle { value } => rsx! {
            Row { label, hint,
                control: rsx! { Toggle { path, value } },
            }
        },
        SettingsRenderFieldKind::Integer { value } => rsx! {
            Row { label, hint,
                control: rsx! { IntInput { path, value } },
            }
        },
        SettingsRenderFieldKind::Number { value, step } => rsx! {
            Row { label, hint,
                control: rsx! { NumberInput { path, value, step } },
            }
        },
        SettingsRenderFieldKind::Text { value, placeholder } => rsx! {
            StackedRow { label, hint,
                control: rsx! { TextInput { path, value, placeholder } },
            }
        },
        SettingsRenderFieldKind::Select { value, options } => {
            if path == "appearance.preset" {
                rsx! {
                    StackedRow { label, hint,
                        control: rsx! { ThemePresetPicker { path, value, options } },
                    }
                }
            } else {
                rsx! {
                    Row { label, hint,
                        control: rsx! { SelectInput { path, value, options } },
                    }
                }
            }
        }
        SettingsRenderFieldKind::Chord { text } => rsx! {
            Row { label, hint,
                control: rsx! { ChordEditor { path, text } },
            }
        },
        SettingsRenderFieldKind::Bindings { rows } => rsx! {
            BindingsField { label, hint, rows }
        },
        SettingsRenderFieldKind::Group { fields } => rsx! {
            div { class: "flex flex-col py-3 first:pt-0 last:pb-0",
                SubgroupHeading { label }
                if let Some(hint) = hint {
                    p { class: "px-1 pb-2 text-xs text-muted-foreground", "{hint}" }
                }
                div { class: "flex flex-col divide-y divide-foreground/[0.06] pl-3",
                    RenderFields { fields, catalog }
                }
            }
        },
        SettingsRenderFieldKind::Array { items } => rsx! {
            div { class: "flex flex-col py-3 first:pt-0 last:pb-0",
                div { class: "flex items-center justify-between pb-2",
                    SubgroupHeading { label }
                    span { class: "text-[11px] text-muted-foreground", "{items.len()}" }
                }
                if let Some(hint) = hint {
                    p { class: "pb-2 text-xs text-muted-foreground", "{hint}" }
                }
                ArrayBody { items, catalog }
            }
        },
        SettingsRenderFieldKind::UpdateCheck {
            button_label,
            disabled,
        } => rsx! {
            Row { label, hint,
                control: rsx! {
                    Button {
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Xs,
                        class: "h-7 px-2.5 text-[11px]".to_string(),
                        disabled,
                        onclick: move |_| {
                            let _ = send(&CheckForUpdatesEvent);
                        },
                        "{button_label}"
                    }
                },
            }
        },
    }
}

#[component]
fn Row(label: String, hint: Option<String>, control: Element) -> Element {
    rsx! {
        div { class: "flex flex-wrap items-center justify-between gap-x-4 gap-y-2 py-2.5 first:pt-0 last:pb-0 sm:flex-nowrap sm:gap-6",
            div { class: "min-w-0 flex-1",
                div { class: "text-xs font-medium text-foreground/90", "{label}" }
                if let Some(hint) = hint {
                    p { class: "mt-0.5 text-[10px] leading-4 text-muted-foreground", "{hint}" }
                }
            }
            div { class: "max-w-full shrink-0", {control} }
        }
    }
}

#[component]
fn StackedRow(label: String, hint: Option<String>, control: Element) -> Element {
    rsx! {
        div { class: "flex flex-col gap-2 py-2.5 first:pt-0 last:pb-0",
            div { class: "flex flex-col gap-0.5",
                div { class: "text-xs font-medium text-foreground/90", "{label}" }
                if let Some(hint) = hint {
                    p { class: "text-[10px] leading-4 text-muted-foreground", "{hint}" }
                }
            }
            {control}
        }
    }
}

#[component]
fn BindingsField(label: String, hint: Option<String>, rows: Vec<SettingsBindingRow>) -> Element {
    rsx! {
        div { class: "flex flex-col py-3 first:pt-0 last:pb-0",
            div { class: "mb-3 flex items-center justify-between gap-2",
                div { class: "text-sm font-medium text-foreground", "{label}" }
                span { class: "text-[11px] text-muted-foreground", "{rows.len()}" }
            }
            if let Some(hint) = hint {
                p { class: "mb-2 text-xs text-muted-foreground", "{hint}" }
            }
            if rows.is_empty() {
                div { class: "text-xs text-muted-foreground", {translate("settings-none")} }
            } else {
                div { class: "flex flex-col gap-1",
                    for (index, row) in rows.into_iter().enumerate() {
                        BindingRow { key: "{index}", row }
                    }
                }
            }
        }
    }
}

#[component]
fn BindingRow(row: SettingsBindingRow) -> Element {
    rsx! {
        div { class: "flex items-center justify-between gap-3 border-b border-foreground/[0.06] px-1 py-2 last:border-b-0 sm:gap-4",
            span { class: "min-w-0 flex-1 truncate font-mono text-xs text-foreground", "{row.command}" }
            div { class: "shrink-0",
                if let Some(path) = row.edit_path {
                    ChordEditor { path, text: row.chord }
                } else {
                    Kbd { text: row.chord }
                }
            }
        }
    }
}

#[component]
fn ArrayBody(items: Vec<SettingsRenderItemId>, catalog: SettingsRenderCatalog) -> Element {
    let Some(first) = items.first().and_then(|id| catalog.item(*id)) else {
        return rsx! {
            div { class: "px-3 py-4 text-center text-xs text-muted-foreground",
                {translate("settings-empty")}
            }
        };
    };
    if matches!(first, SettingsRenderItem::Value { .. }) {
        return rsx! {
            div { class: "flex flex-col gap-1",
                for (index, item_id) in items.into_iter().enumerate() {
                    if let Some(SettingsRenderItem::Value { text }) = catalog.item(item_id) {
                        div { key: "{index}", class: "border-b border-foreground/[0.06] px-1 py-1.5 font-mono text-[11px] text-foreground last:border-b-0",
                            "{text}"
                        }
                    }
                }
            }
        };
    }
    rsx! {
        div { class: "flex flex-col gap-3",
            for (index, item_id) in items.into_iter().enumerate() {
                if let Some(SettingsRenderItem::Object { title, fields }) = catalog.item(item_id) {
                    ArrayItemCard { key: "{index}", title, fields, catalog: catalog.clone() }
                }
            }
        }
    }
}

#[component]
fn ArrayItemCard(
    title: String,
    fields: Vec<SettingsRenderFieldId>,
    catalog: SettingsRenderCatalog,
) -> Element {
    rsx! {
        div { class: "border-b border-foreground/[0.07] py-4 last:border-b-0",
            div { class: "mb-3 flex items-center justify-between gap-2",
                div { class: "min-w-0",
                    div { class: "truncate text-sm font-semibold text-foreground", "{title}" }
                }
                span { class: "px-1 text-[10px] uppercase tracking-wide text-muted-foreground",
                    {translate("settings-item")}
                }
            }
            RenderFields { fields, catalog }
        }
    }
}

#[component]
fn SubgroupHeading(label: String) -> Element {
    rsx! {
        div { class: "px-1 py-1.5",
            div { class: "text-[11px] font-semibold uppercase tracking-wider text-muted-foreground",
                "{label}"
            }
        }
    }
}
