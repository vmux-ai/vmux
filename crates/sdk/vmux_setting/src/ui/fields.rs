use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::field::{FieldLayout, SettingRow};
use vmux_ui::i18n::translate;

use super::controls::{
    ChordEditor, IntInput, Kbd, NumberInput, SelectInput, TextInput, ThemePresetPicker, Toggle,
};
use super::{SettingsCallbacks, SettingsRenderCatalog};
use crate::state::{
    SettingsBindingRow, SettingsRenderField, SettingsRenderFieldId, SettingsRenderFieldKind,
    SettingsRenderItem, SettingsRenderItemId,
};

#[component]
pub(super) fn RenderFields(
    fields: Vec<SettingsRenderFieldId>,
    catalog: SettingsRenderCatalog,
    callbacks: SettingsCallbacks,
) -> Element {
    rsx! {
        div { class: "flex flex-col divide-y divide-border",
            for field_id in fields {
                if let Some(field) = catalog.fields.get(field_id.0 as usize).cloned() {
                    FieldView {
                        key: "{field.path}",
                        field,
                        catalog: catalog.clone(),
                        callbacks: callbacks.clone(),
                    }
                }
            }
        }
    }
}

#[component]
fn FieldView(
    field: SettingsRenderField,
    catalog: SettingsRenderCatalog,
    callbacks: SettingsCallbacks,
) -> Element {
    let SettingsRenderField {
        path,
        label,
        description,
        hint,
        error,
        is_modified,
        default_display: _,
        min,
        max,
        unit,
        kind,
    } = field;
    let sanitized = path
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect::<String>();
    let control_id = format!("vmux-setting-{sanitized}");
    let description = description.or(hint);
    let has_error = error.is_some();
    let has_helper = description.is_some();
    let described_by = match (has_error, has_helper) {
        (true, true) => Some(format!("{control_id}-description {control_id}-error")),
        (true, false) => Some(format!("{control_id}-error")),
        (false, true) => Some(format!("{control_id}-description")),
        (false, false) => None,
    };
    let reset_path = path.clone();
    let on_reset_cb = callbacks.on_reset;
    let on_reset = is_modified.then(|| {
        EventHandler::new(move |()| {
            on_reset_cb.call(reset_path.clone());
        })
    });
    let reset_label = translate("settings-reset-default");

    match kind {
        SettingsRenderFieldKind::Toggle { value } => rsx! {
            SettingRow {
                label,
                html_for: control_id.clone(),
                description,
                error,
                layout: FieldLayout::Inline,
                dirty: is_modified,
                reset_label,
                on_reset,
                Toggle {
                    id: control_id,
                    aria_describedby: described_by,
                    path,
                    value,
                    on_set: callbacks.on_set,
                }
            }
        },
        SettingsRenderFieldKind::Integer { value } => rsx! {
            SettingRow {
                label,
                html_for: control_id.clone(),
                description,
                error,
                layout: FieldLayout::Inline,
                dirty: is_modified,
                reset_label,
                on_reset,
                IntInput {
                    id: control_id,
                    aria_describedby: described_by,
                    path,
                    value,
                    min,
                    max,
                    unit,
                    invalid: has_error,
                    on_edit: callbacks.on_edit,
                }
            }
        },
        SettingsRenderFieldKind::Number { value, step } => rsx! {
            SettingRow {
                label,
                html_for: control_id.clone(),
                description,
                error,
                layout: FieldLayout::Inline,
                dirty: is_modified,
                reset_label,
                on_reset,
                NumberInput {
                    id: control_id,
                    aria_describedby: described_by,
                    path,
                    value,
                    step,
                    min,
                    max,
                    unit,
                    invalid: has_error,
                    on_edit: callbacks.on_edit,
                }
            }
        },
        SettingsRenderFieldKind::Text { value, placeholder } => rsx! {
            SettingRow {
                label,
                html_for: control_id.clone(),
                description,
                error,
                layout: FieldLayout::Stacked,
                dirty: is_modified,
                reset_label,
                on_reset,
                TextInput {
                    id: control_id,
                    aria_describedby: described_by,
                    path,
                    value,
                    placeholder,
                    invalid: has_error,
                    on_edit: callbacks.on_edit,
                }
            }
        },
        SettingsRenderFieldKind::Select { value, options } => {
            if path == "appearance.preset" {
                rsx! {
                    SettingRow {
                        label,
                        description,
                        error,
                        layout: FieldLayout::Stacked,
                        dirty: is_modified,
                        reset_label,
                        on_reset,
                        ThemePresetPicker { path, value, options, on_set: callbacks.on_set }
                    }
                }
            } else {
                rsx! {
                    SettingRow {
                        label,
                        html_for: control_id.clone(),
                        description,
                        error,
                        layout: FieldLayout::Inline,
                        dirty: is_modified,
                        reset_label,
                        on_reset,
                        SelectInput {
                            id: control_id,
                            aria_describedby: described_by,
                            path,
                            value,
                            options,
                            invalid: has_error,
                            on_set: callbacks.on_set,
                        }
                    }
                }
            }
        }
        SettingsRenderFieldKind::Chord { text } => rsx! {
            SettingRow {
                label,
                html_for: control_id.clone(),
                description,
                error,
                layout: FieldLayout::Inline,
                dirty: is_modified,
                reset_label,
                on_reset,
                ChordEditor { id: control_id, path, text, on_set: callbacks.on_set }
            }
        },
        SettingsRenderFieldKind::Bindings { rows } => rsx! {
            BindingsField { label, hint: description, rows, callbacks }
        },
        SettingsRenderFieldKind::Group { fields } => rsx! {
            div { class: "flex flex-col py-3 first:pt-0 last:pb-0",
                SubgroupHeading { label }
                if let Some(helper) = description {
                    p { class: "px-1 pb-2 text-xs text-muted-foreground", "{helper}" }
                }
                div { class: "flex flex-col divide-y divide-foreground/[0.06] pl-3",
                    RenderFields { fields, catalog, callbacks }
                }
            }
        },
        SettingsRenderFieldKind::Array { items } => rsx! {
            div { class: "flex flex-col py-3 first:pt-0 last:pb-0",
                div { class: "flex items-center justify-between pb-2",
                    SubgroupHeading { label }
                    span { class: "text-[11px] text-muted-foreground", "{items.len()}" }
                }
                if let Some(helper) = description {
                    p { class: "pb-2 text-xs text-muted-foreground", "{helper}" }
                }
                ArrayBody { items, catalog, callbacks }
            }
        },
        SettingsRenderFieldKind::UpdateCheck {
            button_label,
            disabled,
        } => rsx! {
            SettingRow {
                label,
                description,
                layout: FieldLayout::Inline,
                Button {
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Xs,
                    class: "h-7 px-2.5 text-[11px]".to_string(),
                    disabled,
                    onclick: move |_| {
                        if let Some(handler) = callbacks.on_check_updates {
                            handler.call(());
                        }
                    },
                    "{button_label}"
                }
            }
        },
    }
}

#[component]
fn BindingsField(
    label: String,
    hint: Option<String>,
    rows: Vec<SettingsBindingRow>,
    callbacks: SettingsCallbacks,
) -> Element {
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
                        BindingRow { key: "{index}", index, row, callbacks: callbacks.clone() }
                    }
                }
            }
        }
    }
}

#[component]
fn BindingRow(index: usize, row: SettingsBindingRow, callbacks: SettingsCallbacks) -> Element {
    rsx! {
        div { class: "flex items-center justify-between gap-3 border-b border-foreground/[0.06] px-1 py-2 last:border-b-0 sm:gap-4",
            span { class: "min-w-0 flex-1 truncate font-mono text-xs text-foreground", "{row.command}" }
            div { class: "shrink-0",
                if let Some(path) = row.edit_path {
                    ChordEditor {
                        id: format!("vmux-setting-binding-{index}"),
                        path,
                        text: row.chord,
                        on_set: callbacks.on_set,
                    }
                } else {
                    Kbd { text: row.chord }
                }
            }
        }
    }
}

#[component]
fn ArrayBody(
    items: Vec<SettingsRenderItemId>,
    catalog: SettingsRenderCatalog,
    callbacks: SettingsCallbacks,
) -> Element {
    let Some(first) = items
        .first()
        .and_then(|id| catalog.items.get(id.0 as usize).cloned())
    else {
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
                    if let Some(SettingsRenderItem::Value { text }) =
                        catalog.items.get(item_id.0 as usize).cloned()
                    {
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
                if let Some(SettingsRenderItem::Object { title, fields }) =
                    catalog.items.get(item_id.0 as usize).cloned()
                {
                    ArrayItemCard {
                        key: "{index}",
                        title,
                        fields,
                        catalog: catalog.clone(),
                        callbacks: callbacks.clone(),
                    }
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
    callbacks: SettingsCallbacks,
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
            RenderFields { fields, catalog, callbacks }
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
