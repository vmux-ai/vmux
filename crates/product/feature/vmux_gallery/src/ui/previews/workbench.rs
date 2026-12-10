use crate::{
    GalleryCheckedRequest, GalleryClickRequest, GalleryTextRequest, GalleryUiState, Story,
};
use dioxus::prelude::*;
use vmux_ui::components::command_palette::{
    CommandPalette, CommandPaletteItem, PaletteNavigationIntent,
};
use vmux_ui::components::kanban::{KanbanBoard, KanbanCard, KanbanColumn, KanbanMoveIntent};
use vmux_ui::components::sortable::{DropIndicator, DropPlacement};
use vmux_ui::components::toast::{ToastItem, ToastStack, ToastTone};
use vmux_ui::components::tree_view::{TreeNode, TreeView};
use vmux_ui::hooks::send;

#[component]
pub(crate) fn WorkbenchPreview(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let toasts = vec![
        ToastItem {
            id: "t1".into(),
            title: "Build succeeded".into(),
            detail: Some("vmux_sdk compiled in 1.8s".into()),
            tone: ToastTone::Success,
            action_label: Some("Open".into()),
        },
        ToastItem {
            id: "t2".into(),
            title: "Cache stale".into(),
            detail: Some("Refreshing in background".into()),
            tone: ToastTone::Warning,
            action_label: None,
        },
    ];
    let columns = vec![
        KanbanColumn {
            id: "todo".into(),
            title: "Todo".into(),
            cards: vec![KanbanCard {
                id: "k1".into(),
                title: "Add ToastPlugin".into(),
                subtitle: Some("vmux_ecs".into()),
                badge: Some("ECS".into()),
            }],
        },
        KanbanColumn {
            id: "done".into(),
            title: "Done".into(),
            cards: vec![KanbanCard {
                id: "k2".into(),
                title: "Add QueryPlugin".into(),
                subtitle: Some("vmux_query".into()),
                badge: Some("SDK".into()),
            }],
        },
    ];
    let palette_items = vec![
        CommandPaletteItem {
            id: "open-file".into(),
            label: "Open File".into(),
            section: "Editor".into(),
            shortcut: Some("⌘P".into()),
        },
        CommandPaletteItem {
            id: "run-tests".into(),
            label: "Run Workspace Tests".into(),
            section: "DX".into(),
            shortcut: Some("⌘T".into()),
        },
    ];
    let selected_idx = match state.choice.as_str() {
        "two" => 1,
        _ => 0,
    };
    let tree_nodes = vec![TreeNode {
        id: "crates".into(),
        label: "crates".into(),
        badge: Some("2".into()),
        children: vec![
            TreeNode {
                id: "sdk".into(),
                label: "sdk".into(),
                badge: Some("32".into()),
                children: Vec::new(),
            },
            TreeNode {
                id: "product".into(),
                label: "product".into(),
                badge: Some("36".into()),
                children: Vec::new(),
            },
        ],
    }];
    let expanded_ids = if state.checked {
        vec!["crates".into()]
    } else {
        Vec::new()
    };
    let placement = match state.choice.as_str() {
        "two" => DropPlacement::Inside,
        "three" => DropPlacement::After,
        _ => DropPlacement::Before,
    };

    rsx! {
        fieldset { disabled: state.disabled, class: "mx-auto w-full max-w-3xl space-y-6",
            match state.story {
                Story::ToastStack => rsx! {
                    ToastStack {
                        items: toasts,
                        on_dismiss: move |id| {
                            let _ = send(&GalleryClickRequest { revision, label: format!("Toast.dismiss:{id}") });
                        },
                        on_action: move |id| {
                            let _ = send(&GalleryClickRequest { revision, label: format!("Toast.action:{id}") });
                        },
                    }
                },
                Story::KanbanBoard => rsx! {
                    KanbanBoard {
                        columns,
                        on_card_click: move |id| {
                            let _ = send(&GalleryClickRequest { revision, label: format!("Kanban.click:{id}") });
                        },
                        on_move_card: move |intent: KanbanMoveIntent| {
                            let _ = send(&GalleryClickRequest {
                                revision,
                                label: format!("Kanban.move:{}->{}", intent.card_id, intent.target_column_id),
                            });
                        },
                    }
                },
                Story::CommandPalette => rsx! {
                    CommandPalette {
                        open: true,
                        query: state.text.clone(),
                        items: palette_items,
                        selected_index: selected_idx,
                        on_query_change: move |text| {
                            let _ = send(&GalleryTextRequest { revision, text });
                        },
                        on_select: move |id| {
                            let _ = send(&GalleryClickRequest { revision, label: format!("Palette.select:{id}") });
                        },
                        on_navigate: move |intent: PaletteNavigationIntent| {
                            let _ = send(&GalleryClickRequest { revision, label: format!("Palette.nav:{intent:?}") });
                        },
                    }
                },
                Story::TreeView => rsx! {
                    TreeView {
                        nodes: tree_nodes,
                        expanded_ids,
                        selected_id: Some("crates".into()),
                        on_toggle_expand: move |_| {
                            let _ = send(&GalleryCheckedRequest { revision, checked: !state.checked });
                        },
                        on_select: move |id| {
                            let _ = send(&GalleryClickRequest { revision, label: format!("Tree.select:{id}") });
                        },
                    }
                },
                Story::DropIndicator => rsx! {
                    DropIndicator {
                        placement,
                        active: state.checked,
                        class: "rounded-lg bg-card p-4 text-ui-xs ring-1 ring-border/70",
                        "Drop target row"
                    }
                },
                _ => rsx! {},
            }
        }
    }
}
