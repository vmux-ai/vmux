use crate::{
    GalleryCheckedRequest, GalleryChoiceRequest, GalleryClickRequest, GalleryDialogRequest,
    GalleryTextRequest, GalleryUiState, Story,
};
use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::collection_toolbar::{
    BulkActionItem, CollectionToolbar, FilterChip, SortOption,
};
use vmux_ui::components::key_recorder::{KeyRecorder, KeyRecorderConflict, RecordedChord};
use vmux_ui::components::master_detail_shell::MasterDetailShell;
use vmux_ui::components::shortcut_overlay::{ShortcutEntry, ShortcutGroup, ShortcutOverlay};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

#[component]
pub(crate) fn ShellsPreview(state: GalleryUiState) -> Element {
    let disabled = state.disabled;
    rsx! {
        fieldset { disabled, class: "mx-auto w-full max-w-3xl space-y-6",
            match state.story {
                Story::MasterDetailShell => rsx! { MasterDetailShellShowcase { state } },
                Story::CollectionToolbar => rsx! { CollectionToolbarShowcase { state } },
                Story::KeyRecorder => rsx! { KeyRecorderShowcase { state } },
                Story::ShortcutOverlay => rsx! { ShortcutOverlayShowcase { state } },
                _ => rsx! {},
            }
        }
    }
}

#[component]
fn MasterDetailShellShowcase(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let inspector_open = state.checked;

    rsx! {
        div { class: "h-72 overflow-hidden rounded-lg ring-1 ring-border/70",
            MasterDetailShell {
                sidebar_width: 190,
                inspector_width: 200,
                sidebar_open: true,
                inspector_open,
                sidebar_label: "Navigation".to_string(),
                detail_label: "Workspace".to_string(),
                inspector_label: "Inspector".to_string(),
                on_toggle_inspector: move |checked| {
                    let _ = send(&GalleryCheckedRequest { revision, checked });
                },
                header: Some(rsx! {
                    div { class: "flex items-center justify-between px-3 py-1.5 text-ui-xs font-medium text-foreground",
                        span { "MasterDetailShell" }
                        span { class: "font-mono text-[10px] text-muted-foreground", "3-pane" }
                    }
                }),
                sidebar: rsx! {
                    div { class: "flex flex-col gap-1 p-2 text-ui-xs text-muted-foreground",
                        div { class: "rounded-md bg-surface-hover px-2 py-1 font-medium text-foreground", "Plugins" }
                        div { class: "rounded-md px-2 py-1", "Entities" }
                        div { class: "rounded-md px-2 py-1", "Timeline" }
                    }
                },
                detail: rsx! {
                    div { class: "flex h-full items-center justify-center p-4 text-ui-xs text-muted-foreground",
                        "Primary detail canvas"
                    }
                },
                inspector: Some(rsx! {
                    div { class: "space-y-1.5 p-3 text-ui-xs text-muted-foreground",
                        p { class: "font-medium text-foreground", "Properties" }
                        p { class: "font-mono text-[10px]", "entity: #42" }
                        p { class: "font-mono text-[10px]", "status: ready" }
                    }
                }),
            }
        }
    }
}

#[component]
fn CollectionToolbarShowcase(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let active_sort = match state.choice.as_str() {
        "two" => "name",
        "three" => "count",
        _ => "updated",
    };
    let filters = vec![
        FilterChip {
            id: "active".into(),
            label: "Active".into(),
            active: state.checked,
            count: Some(12),
        },
        FilterChip {
            id: "archived".into(),
            label: "Archived".into(),
            active: false,
            count: Some(3),
        },
    ];
    let sort_options = vec![
        SortOption {
            id: "updated".into(),
            label: "Updated".into(),
        },
        SortOption {
            id: "name".into(),
            label: "Name".into(),
        },
        SortOption {
            id: "count".into(),
            label: "Count".into(),
        },
    ];
    let bulk_actions = vec![
        BulkActionItem {
            id: "archive".into(),
            label: "Archive".into(),
            destructive: false,
            disabled: false,
        },
        BulkActionItem {
            id: "delete".into(),
            label: "Delete".into(),
            destructive: true,
            disabled: false,
        },
    ];

    rsx! {
        div { class: "overflow-hidden rounded-lg ring-1 ring-border/70",
            CollectionToolbar {
                search_query: state.text.clone(),
                on_search_change: move |text| {
                    let _ = send(&GalleryTextRequest { revision, text });
                },
                filters,
                on_toggle_filter: move |id| {
                    let _ = send(&GalleryClickRequest {
                        revision,
                        label: format!("CollectionToolbar.filter:{id}"),
                    });
                    let _ = send(&GalleryCheckedRequest {
                        revision,
                        checked: !state.checked,
                    });
                },
                on_clear_filters: move |_| {
                    let _ = send(&GalleryCheckedRequest {
                        revision,
                        checked: false,
                    });
                },
                sort_options,
                active_sort: active_sort.to_string(),
                on_sort_change: move |next: String| {
                    let choice = match next.as_str() {
                        "name" => "two",
                        "count" => "three",
                        _ => "one",
                    };
                    let _ = send(&GalleryChoiceRequest {
                        revision,
                        choice: choice.into(),
                    });
                },
                bulk_actions,
                selected_count: if state.checked { 2 } else { 0 },
                on_bulk_action: move |id| {
                    let _ = send(&GalleryClickRequest {
                        revision,
                        label: format!("CollectionToolbar.bulk:{id}"),
                    });
                },
                on_clear_selection: move |_| {
                    let _ = send(&GalleryCheckedRequest {
                        revision,
                        checked: false,
                    });
                },
                visible_count: Some(if state.checked { 12 } else { 15 }),
                total_count: Some(15),
            }
        }
    }
}

#[component]
fn KeyRecorderShowcase(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let chord = Some(RecordedChord {
        ctrl: false,
        alt: false,
        shift: state.checked,
        meta: true,
        key: "K".into(),
    });
    let conflict = state.checked.then(|| KeyRecorderConflict {
        command_id: "command.palette".into(),
        command_label: "Command Palette".into(),
        message: "Already bound to Command Palette".into(),
    });

    rsx! {
        div { class: "max-w-sm",
            KeyRecorder {
                value: chord,
                conflict,
                disabled: state.disabled,
                on_record: move |recorded: RecordedChord| {
                    let _ = send(&GalleryClickRequest {
                        revision,
                        label: format!("KeyRecorder.record:{recorded}"),
                    });
                },
                on_clear: move |_| {
                    let _ = send(&GalleryClickRequest {
                        revision,
                        label: "KeyRecorder.clear".into(),
                    });
                },
                on_cancel: move |_| {
                    let _ = send(&GalleryClickRequest {
                        revision,
                        label: "KeyRecorder.cancel".into(),
                    });
                },
            }
        }
    }
}

#[component]
fn ShortcutOverlayShowcase(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let groups = vec![
        ShortcutGroup {
            scope: "Global".into(),
            entries: vec![
                ShortcutEntry {
                    id: "palette".into(),
                    label: "Command Palette".into(),
                    description: "Open quick command switcher".into(),
                    keys: vec!["⌘".into(), "K".into()],
                    keywords: vec!["search".into()],
                },
                ShortcutEntry {
                    id: "shortcuts".into(),
                    label: "Keyboard Shortcuts".into(),
                    description: "Show keybinding reference".into(),
                    keys: vec!["⌘".into(), "/".into()],
                    keywords: vec!["help".into()],
                },
            ],
        },
        ShortcutGroup {
            scope: "Workspace".into(),
            entries: vec![ShortcutEntry {
                id: "split-pane".into(),
                label: "Split Pane".into(),
                description: "Split active stack horizontally".into(),
                keys: vec!["⌘".into(), "D".into()],
                keywords: vec!["split".into(), "pane".into()],
            }],
        },
    ];

    rsx! {
        div { class: "space-y-3",
            Button {
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Sm,
                onclick: move |_| {
                    let _ = send(&GalleryDialogRequest {
                        revision,
                        open: true,
                    });
                },
                {translate("shortcuts-title")}
            }
            ShortcutOverlay {
                open: state.dialog_open,
                groups,
                query: state.text.clone(),
                on_query_change: move |text| {
                    let _ = send(&GalleryTextRequest { revision, text });
                },
                on_close: move |_| {
                    let _ = send(&GalleryDialogRequest {
                        revision,
                        open: false,
                    });
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[test]
    fn shells_preview_renders_all_four_shell_and_shortcut_primitives() {
        for (story, expected_marker, open_dialog) in [
            (Story::MasterDetailShell, "data-vmux-master-detail", false),
            (
                Story::CollectionToolbar,
                "data-vmux-collection-toolbar",
                false,
            ),
            (Story::KeyRecorder, "data-vmux-key-recorder", false),
            (Story::ShortcutOverlay, "data-vmux-shortcut-overlay", true),
        ] {
            let state = GalleryUiState {
                story,
                checked: true,
                dialog_open: open_dialog,
                ..Default::default()
            };
            let mut dom = VirtualDom::new_with_props(ShellsPreview, ShellsPreviewProps { state });
            dom.rebuild_in_place();
            let html = dioxus_ssr::render(&dom);
            assert!(
                html.contains(expected_marker),
                "expected {expected_marker} for {story:?}, got: {html}"
            );
        }
    }
}
