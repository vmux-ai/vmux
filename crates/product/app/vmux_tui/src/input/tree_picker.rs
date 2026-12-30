use std::collections::HashSet;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_layout::pane::{DismissDisplayPanesRequest, SelectPaneIndexRequest};
use vmux_layout::tab::{JumpToNodeRequest, RenameTabRequest};

use crate::framework::TuiKeyEvent;
use crate::input::{CsiInput, RawKeyInput};
use crate::session::{FindWindowModal, RenameTabModal, TreePickerModal, TuiDisplay};
use crate::world::{
    FindWindowEntry, PowerOverlayState, TreeEntry, TreeEntryKind, WorkspaceTreeQuery,
    WorkspaceWindowQuery,
};

#[derive(Clone, Copy)]
struct ModalKeyInput<'a>(&'a [u8]);

impl TryFrom<ModalKeyInput<'_>> for (u8, usize) {
    type Error = ();

    fn try_from(input: ModalKeyInput<'_>) -> Result<Self, Self::Error> {
        if let Some(decoded) = Option::<(u8, usize)>::from(CsiInput(input.0)) {
            return Ok(decoded);
        }
        if let Some(len) = Option::<usize>::from(CsiInput(input.0)) {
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

struct TreeExpand<'a>(&'a mut HashSet<Entity>, Option<&'a TreeEntry>);

impl From<TreeExpand<'_>> for () {
    fn from(TreeExpand(collapsed, entry): TreeExpand<'_>) -> Self {
        let Some(entry) = entry else {
            return;
        };
        match entry.kind {
            TreeEntryKind::Space { space, .. } => {
                collapsed.remove(&space);
            }
            TreeEntryKind::Tab { tab, .. } => {
                collapsed.remove(&tab);
            }
            TreeEntryKind::Pane { .. } => {}
        }
    }
}

struct TreeCollapse<'a>(&'a mut HashSet<Entity>, Option<&'a TreeEntry>);

impl From<TreeCollapse<'_>> for () {
    fn from(TreeCollapse(collapsed, entry): TreeCollapse<'_>) -> Self {
        let Some(entry) = entry else {
            return;
        };
        match entry.kind {
            TreeEntryKind::Space { space, .. } => {
                collapsed.insert(space);
            }
            TreeEntryKind::Tab { tab, .. } | TreeEntryKind::Pane { tab, .. } => {
                collapsed.insert(tab);
            }
        }
    }
}

struct TreeToggle<'a>(&'a mut HashSet<Entity>, Option<&'a TreeEntry>);

impl From<TreeToggle<'_>> for () {
    fn from(TreeToggle(collapsed, entry): TreeToggle<'_>) -> Self {
        let Some(entry) = entry else {
            return;
        };
        let target = match entry.kind {
            TreeEntryKind::Space { space, .. } => Some(space),
            TreeEntryKind::Tab { tab, .. } => Some(tab),
            TreeEntryKind::Pane { .. } => None,
        };
        if let Some(target) = target
            && !collapsed.remove(&target)
        {
            collapsed.insert(target);
        }
    }
}

#[derive(Clone, Copy)]
struct TreePickerStep {
    consumed: usize,
    close: bool,
    jump: Option<JumpToNodeRequest>,
}

impl From<(&[u8], &mut TreePickerModal, &[TreeEntry])> for TreePickerStep {
    fn from((bytes, modal, entries): (&[u8], &mut TreePickerModal, &[TreeEntry])) -> Self {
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
                return Self {
                    consumed: 3,
                    close: false,
                    jump: None,
                };
            }
            [0x1b, b'[' | b'O', b'B', ..] => {
                if len > 0 {
                    modal.selected = (modal.selected + 1) % len;
                }
                return Self {
                    consumed: 3,
                    close: false,
                    jump: None,
                };
            }
            [0x1b, b'[' | b'O', b'C', ..] => {
                let () = TreeExpand(&mut modal.collapsed, entries.get(selected)).into();
                return Self {
                    consumed: 3,
                    close: false,
                    jump: None,
                };
            }
            [0x1b, b'[' | b'O', b'D', ..] => {
                let () = TreeCollapse(&mut modal.collapsed, entries.get(selected)).into();
                return Self {
                    consumed: 3,
                    close: false,
                    jump: None,
                };
            }
            _ => {}
        }
        let (byte, consumed) = <(u8, usize)>::try_from(ModalKeyInput(bytes)).unwrap_or((0, 1));
        let mut close = false;
        let mut jump = None;
        match byte {
            0x1b | 0x03 | b'q' => close = true,
            b'k' | 0x10 if len > 0 => modal.selected = (modal.selected + len - 1) % len,
            b'j' | 0x0e if len > 0 => modal.selected = (modal.selected + 1) % len,
            b'l' => {
                let () = TreeExpand(&mut modal.collapsed, entries.get(selected)).into();
            }
            b'h' => {
                let () = TreeCollapse(&mut modal.collapsed, entries.get(selected)).into();
            }
            b' ' => {
                let () = TreeToggle(&mut modal.collapsed, entries.get(selected)).into();
            }
            b'\r' | b'\n' => {
                if let Some(entry) = entries.get(selected) {
                    jump = Some(match entry.kind {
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
                    });
                }
                close = true;
            }
            _ => {}
        }
        Self {
            consumed,
            close,
            jump,
        }
    }
}

#[derive(Clone, Copy)]
struct FindWindowStep {
    consumed: usize,
    close: bool,
    jump: Option<JumpToNodeRequest>,
}

impl From<(&[u8], &mut FindWindowModal, &[FindWindowEntry])> for FindWindowStep {
    fn from((bytes, modal, entries): (&[u8], &mut FindWindowModal, &[FindWindowEntry])) -> Self {
        let len = entries.len();
        if len > 0 && modal.selected >= len {
            modal.selected = len - 1;
        }
        match bytes {
            [0x1b, b'[' | b'O', b'A', ..] => {
                if len > 0 {
                    modal.selected = (modal.selected + len - 1) % len;
                }
                return Self {
                    consumed: 3,
                    close: false,
                    jump: None,
                };
            }
            [0x1b, b'[' | b'O', b'B', ..] => {
                if len > 0 {
                    modal.selected = (modal.selected + 1) % len;
                }
                return Self {
                    consumed: 3,
                    close: false,
                    jump: None,
                };
            }
            _ => {}
        }
        let Ok((byte, consumed)) = <(u8, usize)>::try_from(ModalKeyInput(bytes)) else {
            if let Some((event, consumed)) =
                Option::<(TuiKeyEvent, usize)>::from(RawKeyInput(bytes))
            {
                if let Some(ch) = event.ch {
                    modal.query.push(ch);
                    modal.selected = 0;
                }
                return Self {
                    consumed,
                    close: false,
                    jump: None,
                };
            }
            return Self {
                consumed: 1,
                close: false,
                jump: None,
            };
        };
        let mut close = false;
        let mut jump = None;
        match byte {
            0x1b | 0x03 => close = true,
            0x10 if len > 0 => modal.selected = (modal.selected + len - 1) % len,
            0x0e if len > 0 => modal.selected = (modal.selected + 1) % len,
            0x7f | 0x08 => {
                modal.query.pop();
                modal.selected = 0;
            }
            0x15 => {
                modal.query.clear();
                modal.selected = 0;
            }
            b'\r' | b'\n' => {
                if let Some(entry) = entries.get(modal.selected) {
                    jump = Some(JumpToNodeRequest {
                        space: Some(entry.space),
                        tab: Some(entry.tab),
                        pane: Some(entry.pane),
                    });
                }
                close = true;
            }
            0x20..=0x7e => {
                modal.query.push(byte as char);
                modal.selected = 0;
            }
            _ => {}
        }
        Self {
            consumed,
            close,
            jump,
        }
    }
}

#[derive(Clone, Copy)]
struct RenameTabStep {
    consumed: usize,
    close: bool,
    commit: bool,
}

impl From<(&[u8], &mut String)> for RenameTabStep {
    fn from((bytes, draft): (&[u8], &mut String)) -> Self {
        let Ok((byte, consumed)) = <(u8, usize)>::try_from(ModalKeyInput(bytes)) else {
            if let Some((event, consumed)) =
                Option::<(TuiKeyEvent, usize)>::from(RawKeyInput(bytes))
            {
                if let Some(ch) = event.ch {
                    draft.push(ch);
                }
                return Self {
                    consumed,
                    close: false,
                    commit: false,
                };
            }
            return Self {
                consumed: 1,
                close: false,
                commit: false,
            };
        };
        let mut close = false;
        let mut commit = false;
        match byte {
            0x1b | 0x03 => close = true,
            0x7f | 0x08 => {
                draft.pop();
            }
            0x15 => draft.clear(),
            b'\r' | b'\n' => {
                commit = true;
                close = true;
            }
            0x20..=0x7e => draft.push(byte as char),
            _ => {}
        }
        Self {
            consumed,
            close,
            commit,
        }
    }
}

#[derive(SystemParam)]
pub(crate) struct PowerModalInput<'w, 's> {
    power: PowerOverlayState<'w, 's>,
    select_pane_index: MessageWriter<'w, SelectPaneIndexRequest>,
    dismiss_display_panes: MessageWriter<'w, DismissDisplayPanesRequest>,
    rename_tabs: Query<'w, 's, (Entity, &'static mut RenameTabModal)>,
    tree_pickers: Query<'w, 's, (Entity, &'static mut TreePickerModal)>,
    find_windows: Query<'w, 's, (Entity, &'static mut FindWindowModal)>,
    commands: Commands<'w, 's>,
}

impl PowerModalInput<'_, '_> {
    pub(crate) fn handle(&mut self, bytes: &[u8], display: &mut TuiDisplay) -> Option<usize> {
        if self.power.active_display_panes().is_some() {
            let (byte, consumed) = match Option::<(u8, usize)>::from(CsiInput(bytes)) {
                Some(decoded) => decoded,
                None => match Option::<usize>::from(CsiInput(bytes)) {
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
            return Some(consumed);
        }
        if let Ok((entity, mut modal)) = self.rename_tabs.single_mut() {
            let step = RenameTabStep::from((bytes, &mut modal.draft));
            if step.commit {
                let trimmed = modal.draft.trim().to_owned();
                if !trimmed.is_empty() {
                    self.commands.write_message(RenameTabRequest {
                        tab: Some(modal.tab.to_bits().to_string()),
                        name: Some(trimmed),
                    });
                }
            }
            if step.close {
                self.commands.entity(entity).try_despawn();
                display.modal_closed = true;
            }
            display.full_clear = true;
            return Some(step.consumed);
        }
        if let Ok((entity, mut modal)) = self.tree_pickers.single_mut() {
            let entries = Vec::<TreeEntry>::from(WorkspaceTreeQuery(&self.power, &modal.collapsed));
            let step = TreePickerStep::from((bytes, &mut *modal, entries.as_slice()));
            if let Some(jump) = step.jump {
                self.commands.write_message(jump);
            }
            if step.close {
                self.commands.entity(entity).try_despawn();
                display.modal_closed = true;
            }
            display.full_clear = true;
            return Some(step.consumed);
        }
        if let Ok((entity, mut modal)) = self.find_windows.single_mut() {
            let entries = Vec::<FindWindowEntry>::from(WorkspaceWindowQuery(
                &self.power,
                modal.query.as_str(),
            ));
            let step = FindWindowStep::from((bytes, &mut *modal, entries.as_slice()));
            if let Some(jump) = step.jump {
                self.commands.write_message(jump);
            }
            if step.close {
                self.commands.entity(entity).try_despawn();
                display.modal_closed = true;
            }
            display.full_clear = true;
            return Some(step.consumed);
        }
        None
    }
}
