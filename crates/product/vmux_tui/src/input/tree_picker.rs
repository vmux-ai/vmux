use std::collections::HashSet;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_layout::pane::{DismissDisplayPanesRequest, SelectPaneIndexRequest};
use vmux_layout::tab::{JumpToNodeRequest, RenameTabRequest};

use crate::input::{CsiInput, RawKeyInput};
use crate::session::{FindWindowModal, RenameTabModal, TreePickerModal, TuiDisplay};
use crate::world::{
    PowerOverlayState, TreeEntry, TreeEntryKind, WorkspaceTreeQuery, WorkspaceWindowQuery,
};

#[derive(Clone, Copy)]
struct ModalKeyInput<'a>(&'a [u8]);

impl TryFrom<ModalKeyInput<'_>> for (u8, usize) {
    type Error = ();

    fn try_from(input: ModalKeyInput<'_>) -> Result<Self, Self::Error> {
        if let Some(decoded) = CsiInput(input.0).modal_byte() {
            return Ok(decoded);
        }
        if let Some(len) = CsiInput(input.0).csi_len() {
            return Ok((0, len));
        }
        if matches!(input.0, [0x1b, b'O', _, ..]) {
            return Ok((0, 3));
        }
        input
            .0
            .first()
            .copied()
            .filter(|b| *b < 0x80)
            .map(|b| (b, 1))
            .ok_or(())
    }
}

struct TreeCollapseOps<'a>(&'a mut HashSet<Entity>);

impl TreeCollapseOps<'_> {
    fn expand(&mut self, entry: Option<&TreeEntry>) {
        let Some(entry) = entry else {
            return;
        };
        match entry.kind {
            TreeEntryKind::Space { space, .. } => {
                self.0.remove(&space);
            }
            TreeEntryKind::Tab { tab, .. } => {
                self.0.remove(&tab);
            }
            TreeEntryKind::Pane { .. } => {}
        }
    }

    fn collapse(&mut self, entry: Option<&TreeEntry>) {
        let Some(entry) = entry else {
            return;
        };
        match entry.kind {
            TreeEntryKind::Space { space, .. } => {
                self.0.insert(space);
            }
            TreeEntryKind::Tab { tab, .. } | TreeEntryKind::Pane { tab, .. } => {
                self.0.insert(tab);
            }
        }
    }

    fn toggle(&mut self, entry: Option<&TreeEntry>) {
        let Some(entry) = entry else {
            return;
        };
        let target = match entry.kind {
            TreeEntryKind::Space { space, .. } => Some(space),
            TreeEntryKind::Tab { tab, .. } => Some(tab),
            TreeEntryKind::Pane { .. } => None,
        };
        if let Some(target) = target
            && !self.0.remove(&target)
        {
            self.0.insert(target);
        }
    }
}

#[derive(SystemParam)]
struct TreePickerHandler<'w, 's> {
    modals: Query<'w, 's, (Entity, &'static mut TreePickerModal)>,
    tree: WorkspaceTreeQuery<'w, 's>,
    commands: Commands<'w, 's>,
}

impl TreePickerHandler<'_, '_> {
    fn handle(&mut self, bytes: &[u8], display: &mut TuiDisplay) -> Option<usize> {
        let Ok((entity, mut modal)) = self.modals.single_mut() else {
            return None;
        };
        let entries = self.tree.entries(&modal.collapsed);
        let len = entries.len();
        if len > 0 && modal.selected >= len {
            modal.selected = len - 1;
        }
        let selected = modal.selected;
        match bytes {
            [0x1b, b'[' | b'O', b'A', ..] => {
                if len > 0 {
                    modal.selected = (modal.selected + len - 1) % len;
                }
                display.full_clear = true;
                return Some(3);
            }
            [0x1b, b'[' | b'O', b'B', ..] => {
                if len > 0 {
                    modal.selected = (modal.selected + 1) % len;
                }
                display.full_clear = true;
                return Some(3);
            }
            [0x1b, b'[' | b'O', b'C', ..] => {
                TreeCollapseOps(&mut modal.collapsed).expand(entries.get(selected));
                display.full_clear = true;
                return Some(3);
            }
            [0x1b, b'[' | b'O', b'D', ..] => {
                TreeCollapseOps(&mut modal.collapsed).collapse(entries.get(selected));
                display.full_clear = true;
                return Some(3);
            }
            _ => {}
        }
        let (byte, consumed) = <(u8, usize)>::try_from(ModalKeyInput(bytes)).unwrap_or((0, 1));
        match byte {
            0x1b | 0x03 | b'q' => {
                self.commands.entity(entity).try_despawn();
                display.modal_closed = true;
                display.full_clear = true;
            }
            b'k' | 0x10 if len > 0 => {
                modal.selected = (modal.selected + len - 1) % len;
                display.full_clear = true;
            }
            b'j' | 0x0e if len > 0 => {
                modal.selected = (modal.selected + 1) % len;
                display.full_clear = true;
            }
            b'l' => {
                TreeCollapseOps(&mut modal.collapsed).expand(entries.get(selected));
                display.full_clear = true;
            }
            b'h' => {
                TreeCollapseOps(&mut modal.collapsed).collapse(entries.get(selected));
                display.full_clear = true;
            }
            b' ' => {
                TreeCollapseOps(&mut modal.collapsed).toggle(entries.get(selected));
                display.full_clear = true;
            }
            b'\r' | b'\n' => {
                if let Some(entry) = entries.get(selected) {
                    let jump = match entry.kind {
                        TreeEntryKind::Space { space, .. } => JumpToNodeRequest {
                            space: Some(space),
                            tab: None,
                            pane: None,
                        },
                        TreeEntryKind::Tab { space, tab, .. } => JumpToNodeRequest {
                            space: Some(space),
                            tab: Some(tab),
                            pane: None,
                        },
                        TreeEntryKind::Pane { space, tab, pane } => JumpToNodeRequest {
                            space: Some(space),
                            tab: Some(tab),
                            pane: Some(pane),
                        },
                    };
                    self.commands.write_message(jump);
                }
                self.commands.entity(entity).try_despawn();
                display.modal_closed = true;
                display.full_clear = true;
            }
            _ => {}
        }
        Some(consumed)
    }
}

#[derive(SystemParam)]
struct FindWindowHandler<'w, 's> {
    modals: Query<'w, 's, (Entity, &'static mut FindWindowModal)>,
    windows: WorkspaceWindowQuery<'w, 's>,
    commands: Commands<'w, 's>,
}

impl FindWindowHandler<'_, '_> {
    fn handle(&mut self, bytes: &[u8], display: &mut TuiDisplay) -> Option<usize> {
        let Ok((entity, mut modal)) = self.modals.single_mut() else {
            return None;
        };
        let entries = self.windows.entries(&modal.query);
        let len = entries.len();
        if len > 0 && modal.selected >= len {
            modal.selected = len - 1;
        }
        match bytes {
            [0x1b, b'[' | b'O', b'A', ..] => {
                if len > 0 {
                    modal.selected = (modal.selected + len - 1) % len;
                }
                display.full_clear = true;
                return Some(3);
            }
            [0x1b, b'[' | b'O', b'B', ..] => {
                if len > 0 {
                    modal.selected = (modal.selected + 1) % len;
                }
                display.full_clear = true;
                return Some(3);
            }
            _ => {}
        }
        let Ok((byte, consumed)) = <(u8, usize)>::try_from(ModalKeyInput(bytes)) else {
            if let Some((event, consumed)) = RawKeyInput(bytes).parse() {
                if let Some(ch) = event.ch {
                    modal.query.push(ch);
                    modal.selected = 0;
                    display.full_clear = true;
                }
                return Some(consumed);
            }
            return Some(1);
        };
        match byte {
            0x1b | 0x03 => {
                self.commands.entity(entity).try_despawn();
                display.modal_closed = true;
                display.full_clear = true;
            }
            0x10 if len > 0 => {
                modal.selected = (modal.selected + len - 1) % len;
                display.full_clear = true;
            }
            0x0e if len > 0 => {
                modal.selected = (modal.selected + 1) % len;
                display.full_clear = true;
            }
            0x7f | 0x08 => {
                modal.query.pop();
                modal.selected = 0;
                display.full_clear = true;
            }
            0x15 => {
                modal.query.clear();
                modal.selected = 0;
                display.full_clear = true;
            }
            b'\r' | b'\n' => {
                if let Some(entry) = entries.get(modal.selected) {
                    self.commands.write_message(JumpToNodeRequest {
                        space: Some(entry.space),
                        tab: Some(entry.tab),
                        pane: Some(entry.pane),
                    });
                }
                self.commands.entity(entity).try_despawn();
                display.modal_closed = true;
                display.full_clear = true;
            }
            0x20..=0x7e => {
                modal.query.push(byte as char);
                modal.selected = 0;
                display.full_clear = true;
            }
            _ => {}
        }
        Some(consumed)
    }
}

#[derive(SystemParam)]
struct RenameTabHandler<'w, 's> {
    modals: Query<'w, 's, (Entity, &'static mut RenameTabModal)>,
    commands: Commands<'w, 's>,
}

impl RenameTabHandler<'_, '_> {
    fn handle(&mut self, bytes: &[u8], display: &mut TuiDisplay) -> Option<usize> {
        let Ok((entity, mut modal)) = self.modals.single_mut() else {
            return None;
        };
        let Ok((byte, consumed)) = <(u8, usize)>::try_from(ModalKeyInput(bytes)) else {
            if let Some((event, consumed)) = RawKeyInput(bytes).parse() {
                if let Some(ch) = event.ch {
                    modal.draft.push(ch);
                    display.full_clear = true;
                }
                return Some(consumed);
            }
            return Some(1);
        };
        match byte {
            0x1b | 0x03 => {
                self.commands.entity(entity).try_despawn();
                display.modal_closed = true;
                display.full_clear = true;
            }
            0x7f | 0x08 => {
                modal.draft.pop();
                display.full_clear = true;
            }
            0x15 => {
                modal.draft.clear();
                display.full_clear = true;
            }
            b'\r' | b'\n' => {
                let trimmed = modal.draft.trim().to_owned();
                if !trimmed.is_empty() {
                    self.commands.write_message(RenameTabRequest {
                        tab: Some(modal.tab.to_bits().to_string()),
                        name: Some(trimmed),
                    });
                }
                self.commands.entity(entity).try_despawn();
                display.modal_closed = true;
                display.full_clear = true;
            }
            0x20..=0x7e => {
                modal.draft.push(byte as char);
                display.full_clear = true;
            }
            _ => {}
        }
        Some(consumed)
    }
}

#[derive(SystemParam)]
struct DisplayPanesHandler<'w, 's> {
    power: PowerOverlayState<'w, 's>,
    select_pane_index: MessageWriter<'w, SelectPaneIndexRequest>,
    dismiss_display_panes: MessageWriter<'w, DismissDisplayPanesRequest>,
}

impl DisplayPanesHandler<'_, '_> {
    fn handle(&mut self, bytes: &[u8], display: &mut TuiDisplay) -> Option<usize> {
        self.power.active_display_panes()?;
        let (byte, consumed) = match CsiInput(bytes).modal_byte() {
            Some(decoded) => decoded,
            None => match CsiInput(bytes).csi_len() {
                Some(len) => (0, len),
                None => (*bytes.first()?, 1),
            },
        };
        if byte.is_ascii_digit() {
            self.select_pane_index.write(SelectPaneIndexRequest {
                index: usize::from(byte - b'0'),
            });
        } else {
            self.dismiss_display_panes.write(DismissDisplayPanesRequest);
        }
        display.full_clear = true;
        Some(consumed)
    }
}

#[derive(SystemParam)]
pub(crate) struct PowerModalInput<'w, 's> {
    display_panes: DisplayPanesHandler<'w, 's>,
    rename_tab: RenameTabHandler<'w, 's>,
    tree_picker: TreePickerHandler<'w, 's>,
    find_window: FindWindowHandler<'w, 's>,
}

impl PowerModalInput<'_, '_> {
    pub(crate) fn handle(&mut self, bytes: &[u8], display: &mut TuiDisplay) -> Option<usize> {
        if let Some(consumed) = self.display_panes.handle(bytes, display) {
            return Some(consumed);
        }
        if let Some(consumed) = self.rename_tab.handle(bytes, display) {
            return Some(consumed);
        }
        if let Some(consumed) = self.tree_picker.handle(bytes, display) {
            return Some(consumed);
        }
        self.find_window.handle(bytes, display)
    }
}
