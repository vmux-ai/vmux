use std::vec;

use dioxus::prelude::*;
use vmux_contract::event::{
    EditorCapability, FileCodeActionDismissRequest, FileCodeActionMoveRequest, FileCodeActionPick,
    FileDefinitionRequest, FilePanelPick, FileReferencesRequest, FileRenameDismissRequest,
    FileRenameDraftRequest, FileRenameRequest, FileRenameState, RefItem,
};
use vmux_ui::components::context_menu::FloatingContextMenu;
use vmux_ui::focus::FocusClaim;
use vmux_ui::hooks::{KeyClaimed, send};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::ime::{ImeComposition, ImeKeyHandled, use_ime_guard};
use vmux_ui::navigation::{ListKeyNav, ListNavIntent};

use super::EditorFocus;
use super::key::FileKeys;
use crate::event::FileEditorOperation;

#[component]
pub(super) fn CodeActionMenu(titles: Vec<String>, selected: u32, top: f64, left: f64) -> Element {
    if titles.is_empty() {
        return rsx! {};
    }
    let len = titles.len();
    let chosen = (selected as usize).min(len - 1);
    rsx! {
        div {
            id: EditorMenu::CODE_ACTION_ID,
            tabindex: 0,
            autofocus: true,
            class: "absolute z-50 max-h-56 min-w-64 overflow-auto rounded-lg bg-background/95 py-1 text-xs text-foreground outline-none ring-1 ring-inset ring-primary/30 backdrop-blur-2xl shadow-lg",
            style: "left:{left}px;top:{top}px;",
            onkeydown: move |event| {
                event.stop_propagation();
                let Ok(intent) = ListNavIntent::try_from((
                    ListKeyNav {
                        len,
                        selected: chosen,
                        wrap: true,
                    },
                    &event.key(),
                )) else {
                    return;
                };
                event.prevent_default();
                match intent {
                    ListNavIntent::Move(next) => {
                        let _ = send(&FileCodeActionMoveRequest {
                            next: next != chosen.saturating_sub(1) && (next > chosen || chosen + 1 == len),
                        });
                    }
                    ListNavIntent::Confirm => {
                        let _ = send(&FileCodeActionPick { index: chosen as u32 });
                        () = <()>::from(FocusClaim::from(EditorFocus::FILE));
                    }
                    ListNavIntent::Cancel => {
                        let _ = send(&FileCodeActionDismissRequest);
                        () = <()>::from(FocusClaim::from(EditorFocus::FILE));
                    }
                }
            },
            onblur: move |_| {
                let _ = send(&FileCodeActionDismissRequest);
            },
            for (index, title) in titles.iter().enumerate() {
                div {
                    key: "{index}",
                    class: if index == chosen { "cursor-default px-3 py-1 bg-primary/15" } else { "cursor-default px-3 py-1" },
                    onmousedown: move |event: Event<MouseData>| {
                        event.prevent_default();
                        let _ = send(&FileCodeActionPick { index: index as u32 });
                        () = <()>::from(FocusClaim::from(EditorFocus::FILE));
                    },
                    "{title}"
                }
            }
        }
    }
}

#[component]
pub(super) fn RenameInput(rename: FileRenameState, top: f64, left: f64) -> Element {
    let ime = use_ime_guard();
    rsx! {
        input {
            id: EditorMenu::RENAME_ID,
            autofocus: true,
            spellcheck: false,
            autocomplete: "off",
            class: "absolute z-50 min-w-32 rounded-md bg-background/95 px-2 py-1 text-xs text-foreground ring-1 ring-inset ring-primary/40 outline-none backdrop-blur-2xl shadow-lg",
            style: "left:{left}px;top:{top}px;",
            value: "{rename.draft}",
            oninput: move |event| {
                let _ = send(&FileRenameDraftRequest {
                    draft: event.value(),
                });
            },
            oncompositionstart: move |_| {
                let _ = ImeComposition::from((ime, true));
            },
            oncompositionend: move |_| {
                let _ = ImeComposition::from((ime, false));
            },
            onkeydown: move |event: Event<KeyboardData>| {
                event.stop_propagation();
                if ImeKeyHandled::from((ime, &event)).0 {
                    return;
                }
                match event.key() {
                    Key::Enter => {
                        event.prevent_default();
                        let name = rename.draft.trim().to_string();
                        if !name.is_empty() && name != rename.current {
                            let _ = send(&FileRenameRequest {
                                line: rename.line,
                                col: rename.col,
                                new_name: name,
                            });
                        }
                        let _ = send(&FileRenameDismissRequest);
                        () = <()>::from(FocusClaim::from(EditorFocus::FILE));
                    }
                    Key::Escape => {
                        event.prevent_default();
                        let _ = send(&FileRenameDismissRequest);
                        () = <()>::from(FocusClaim::from(EditorFocus::FILE));
                    }
                    _ => {}
                }
            },
            onblur: move |_| {
                let _ = send(&FileRenameDismissRequest);
            },
        }
    }
}

#[component]
pub(super) fn EditorContextMenu(
    position: Signal<Option<(f64, f64, u32, u32)>>,
    offered: ReadSignal<Vec<EditorCapability>>,
) -> Element {
    let mut position = position;
    let Some((x, y, line, col)) = position() else {
        return rsx! {};
    };
    rsx! {
        FloatingContextMenu {
            open: true,
            x,
            y,
            z_index: 40,
            class: "min-w-56 overflow-hidden bg-foreground/[0.06] py-1 text-foreground/90 ring-1 ring-inset ring-foreground/10 backdrop-blur-2xl shadow-lg dark:shadow-[0_8px_40px_-12px_rgba(0,0,0,0.7)]".to_string(),
            on_dismiss: move |_| position.set(None),
            for (index, row) in EditorMenu::from(offered().as_slice()).into_iter().enumerate() {
                div {
                    key: "{index}",
                    class: if row.opens_group && index > 0 {
                        "mt-1 flex cursor-default items-center gap-6 border-t border-foreground/10 px-3 pt-2 pb-1.5 hover:bg-primary/15"
                    } else {
                        "flex cursor-default items-center gap-6 px-3 py-1.5 hover:bg-primary/15"
                    },
                    onmousedown: move |event: Event<MouseData>| {
                        event.prevent_default();
                        match row.operation {
                            Some(operation) => operation.send(line, col),
                            None if row.label == "editor-go-to-definition" => {
                                let _ = send(&FileDefinitionRequest { line, col });
                            }
                            None => {
                                let _ = send(&FileReferencesRequest { line, col });
                            }
                        }
                        position.set(None);
                    },
                    span { class: "grow whitespace-nowrap", {translate(row.label)} }
                    span { class: "shrink-0 text-[10px] text-foreground/40", "{row.shortcut}" }
                }
            }
        }
    }
}

#[component]
pub(super) fn ReferencesPanel(open: bool, items: Vec<RefItem>, selected: usize) -> Element {
    let keys = use_context::<FileKeys>();
    if !open {
        return rsx! {};
    }
    rsx! {
        div {
            id: "refs-panel",
            tabindex: "0",
            class: "absolute bottom-1 left-4 right-4 z-40 max-h-64 overflow-auto rounded-xl bg-foreground/[0.05] p-1 text-xs text-foreground/90 outline-none ring-1 ring-inset ring-primary/20 backdrop-blur-2xl shadow-lg dark:shadow-[0_8px_40px_-12px_rgba(0,0,0,0.7)]",
            onkeydown: move |event: Event<KeyboardData>| {
                event.stop_propagation();
                let _ = KeyClaimed::from((&keys.claim, &event, |_| false));
            },
            div {
                class: "px-2 py-1 text-[10px] uppercase tracking-wide text-foreground/50",
                {translate_with(
                    "editor-references",
                    &[("count", TranslationValue::Number(items.len() as i64))],
                )}
            }
            for (index, item) in items.iter().enumerate() {
                {
                    rsx! {
                        div {
                            key: "{index}",
                            class: if index == selected { "flex gap-2 rounded bg-primary/15 px-2 py-1" } else { "flex gap-2 rounded px-2 py-1 hover:bg-foreground/[0.05]" },
                            onmousedown: move |event: Event<MouseData>| {
                                event.prevent_default();
                                let _ = send(&FilePanelPick { index: index as u32 });
                            },
                            span { class: "shrink-0 text-primary/80", "{item.display}" }
                            span { class: "truncate text-foreground/60", "{item.preview}" }
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct MenuRow {
    label: &'static str,
    shortcut: &'static str,
    operation: Option<FileEditorOperation>,
    opens_group: bool,
}

struct EditorMenu {
    offered: Vec<EditorCapability>,
}

impl EditorMenu {
    const RENAME_ID: &str = "file-rename";
    const CODE_ACTION_ID: &str = "file-code-action";
}

impl From<&[EditorCapability]> for EditorMenu {
    fn from(offered: &[EditorCapability]) -> Self {
        Self {
            offered: offered.to_vec(),
        }
    }
}

impl IntoIterator for EditorMenu {
    type Item = MenuRow;
    type IntoIter = vec::IntoIter<MenuRow>;

    fn into_iter(self) -> Self::IntoIter {
        let lsp = |label, shortcut, operation, opens_group| MenuRow {
            label,
            shortcut,
            operation: Some(operation),
            opens_group,
        };
        let mut rows = vec![
            MenuRow {
                label: "editor-go-to-definition",
                shortcut: "F12",
                operation: None,
                opens_group: false,
            },
            MenuRow {
                label: "editor-find-references",
                shortcut: "⇧F12",
                operation: None,
                opens_group: false,
            },
        ];
        for (capability, operation, label, shortcut) in [
            (
                EditorCapability::GotoDeclaration,
                FileEditorOperation::GotoDeclaration,
                "editor-go-to-declaration",
                "",
            ),
            (
                EditorCapability::GotoTypeDefinition,
                FileEditorOperation::GotoTypeDefinition,
                "editor-go-to-type-definition",
                "",
            ),
            (
                EditorCapability::GotoImplementation,
                FileEditorOperation::GotoImplementation,
                "editor-go-to-implementation",
                "⌘F12",
            ),
        ] {
            if self.offered.contains(&capability) {
                rows.push(lsp(label, shortcut, operation, false));
            }
        }

        let mut modifying = Vec::new();
        if self.offered.contains(&EditorCapability::Rename) {
            modifying.push(lsp(
                "editor-rename-symbol",
                "F2",
                FileEditorOperation::Rename,
                false,
            ));
        }
        modifying.push(lsp(
            "editor-change-all-occurrences",
            "⌘F2",
            FileEditorOperation::ChangeAllOccurrences,
            false,
        ));
        if self.offered.contains(&EditorCapability::FormatDocument) {
            modifying.push(lsp(
                "editor-format-document",
                "⇧⌥F",
                FileEditorOperation::FormatDocument,
                false,
            ));
        }
        if self.offered.contains(&EditorCapability::FormatSelection) {
            modifying.push(lsp(
                "editor-format-selection",
                "",
                FileEditorOperation::FormatSelection,
                false,
            ));
        }
        if self.offered.contains(&EditorCapability::CodeAction) {
            modifying.push(lsp(
                "editor-code-action",
                "⌃⇧R",
                FileEditorOperation::CodeAction,
                false,
            ));
        }
        if let Some(first) = modifying.first_mut() {
            first.opens_group = true;
        }
        rows.append(&mut modifying);

        rows.push(lsp("editor-cut", "⌘X", FileEditorOperation::Cut, true));
        rows.push(lsp("editor-copy", "⌘C", FileEditorOperation::Copy, false));
        rows.push(lsp("editor-paste", "⌘V", FileEditorOperation::Paste, false));
        rows.push(lsp(
            "editor-command-palette",
            "⇧⌘P",
            FileEditorOperation::CommandPalette,
            true,
        ));
        rows.into_iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl EditorMenu {
        fn labels(offered: &[EditorCapability]) -> Vec<&'static str> {
            Self::from(offered)
                .into_iter()
                .map(|row| row.label)
                .collect()
        }
    }

    #[test]
    fn a_file_without_a_server_keeps_only_the_rows_needing_none() {
        let rows = EditorMenu::labels(&[]);
        assert!(rows.contains(&"editor-cut"));
        assert!(rows.contains(&"editor-change-all-occurrences"));
        assert!(!rows.contains(&"editor-rename-symbol"));
        assert!(!rows.contains(&"editor-format-document"));
    }

    #[test]
    fn a_row_appears_exactly_when_its_server_offers_it() {
        let rows = EditorMenu::labels(&[
            EditorCapability::Rename,
            EditorCapability::GotoImplementation,
        ]);
        assert!(rows.contains(&"editor-rename-symbol"));
        assert!(rows.contains(&"editor-go-to-implementation"));
        assert!(!rows.contains(&"editor-go-to-declaration"));
        assert!(!rows.contains(&"editor-format-selection"));
    }

    #[test]
    fn each_group_opens_exactly_once() {
        let all = [
            EditorCapability::GotoDeclaration,
            EditorCapability::GotoTypeDefinition,
            EditorCapability::GotoImplementation,
            EditorCapability::Rename,
            EditorCapability::FormatDocument,
            EditorCapability::FormatSelection,
        ];
        let opens = EditorMenu::from(all.as_slice())
            .into_iter()
            .filter(|row| row.opens_group)
            .count();
        assert_eq!(opens, 3);
    }
}
