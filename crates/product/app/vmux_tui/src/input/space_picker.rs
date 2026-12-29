use std::mem;

use bevy_ecs::prelude::{Commands, Entity};
use vmux_api::space::{
    SpaceAttachRequest, SpaceCreateRequest, SpaceDeleteRequest, SpaceRenameRequest,
};

use crate::input::{CsiInput, RawKeyInput};
use crate::session::{SpacePickerModal, SpacePickerMode, TuiDisplay, TuiModals};
use crate::world::LayoutProjection;

impl TuiModals<'_, '_> {
    pub(super) fn handle_space_picker_key(
        &mut self,
        bytes: &[u8],
        display: &mut TuiDisplay,
        projection: &LayoutProjection,
    ) -> Option<usize> {
        let Ok((picker_entity, mut picker)) = self.space_pickers.single_mut() else {
            return None;
        };
        if !matches!(picker.mode, SpacePickerMode::Browse) {
            return Some(
                SpacePickerEditor {
                    commands: &mut self.commands,
                    projection,
                }
                .handle(picker_entity, &mut picker, bytes, display),
            );
        }
        let ui = projection.layout_ui().unwrap_or_default();
        let spaces = &ui.spaces.spaces;
        let len = spaces.len();
        match bytes {
            [0x1b, b'[' | b'O', b'A', ..] => {
                if len > 0 {
                    picker.selected = (picker.selected + len - 1) % len;
                }
                return Some(3);
            }
            [0x1b, b'[' | b'O', b'B', ..] => {
                if len > 0 {
                    picker.selected = (picker.selected + 1) % len;
                }
                return Some(3);
            }
            _ => {}
        }
        let (byte, consumed) = match CsiInput(bytes).modal_byte() {
            Some(decoded) => decoded,
            None => match CsiInput(bytes).csi_len() {
                Some(len) => return Some(len),
                None if matches!(bytes, [0x1b, b'O', _, ..]) => return Some(3),
                None => match bytes.first() {
                    Some(&first) => (first, 1),
                    None => return Some(0),
                },
            },
        };
        let webview = projection.layout_entity();
        match byte {
            0x1b | b'q' => {
                self.commands.entity(picker_entity).try_despawn();
                display.modal_closed = true;
                display.full_clear = true;
            }
            b'k' | 0x10 if len > 0 => picker.selected = (picker.selected + len - 1) % len,
            b'j' | 0x0e if len > 0 => picker.selected = (picker.selected + 1) % len,
            b'n' => {
                picker.mode = SpacePickerMode::Create {
                    draft: String::new(),
                };
                display.full_clear = true;
            }
            b'r' => {
                if let Some(space) = spaces.get(picker.selected) {
                    picker.mode = SpacePickerMode::Rename {
                        space_id: space.id.clone(),
                        draft: space.name.clone(),
                    };
                    display.full_clear = true;
                }
            }
            b'x' | b'd' if len > 1 => {
                if let (Some(space), Some(webview)) = (spaces.get(picker.selected), webview) {
                    self.commands.trigger(vmux_ecs::UiEvent {
                        page: webview,
                        payload: SpaceDeleteRequest {
                            space_id: space.id.clone(),
                        },
                    });
                    picker.selected = picker.selected.min(len.saturating_sub(2));
                    display.full_clear = true;
                }
            }
            b'\r' | b'\n' => {
                if let (Some(space), Some(webview)) = (spaces.get(picker.selected), webview) {
                    self.commands.trigger(vmux_ecs::UiEvent {
                        page: webview,
                        payload: SpaceAttachRequest {
                            space_id: space.id.clone(),
                        },
                    });
                }
                self.commands.entity(picker_entity).try_despawn();
                display.modal_closed = true;
                display.full_clear = true;
            }
            _ => {}
        }
        Some(consumed)
    }
}

struct SpacePickerEditor<'a, 'w, 's, 'pw, 'ps> {
    commands: &'a mut Commands<'w, 's>,
    projection: &'a LayoutProjection<'pw, 'ps>,
}

impl SpacePickerEditor<'_, '_, '_, '_, '_> {
    fn handle(
        &mut self,
        picker_entity: Entity,
        picker: &mut SpacePickerModal,
        bytes: &[u8],
        display: &mut TuiDisplay,
    ) -> usize {
        let (byte, consumed) = if let Some(decoded) = CsiInput(bytes).modal_byte() {
            decoded
        } else if let Some(len) = CsiInput(bytes).csi_len() {
            return len;
        } else if matches!(bytes, [0x1b, b'O', _, ..]) {
            return 3;
        } else if let Some(&first) = bytes.first()
            && first < 0x80
        {
            (first, 1)
        } else if let Some((event, consumed)) = RawKeyInput(bytes).parse() {
            if let Some(ch) = event.ch {
                match &mut picker.mode {
                    SpacePickerMode::Create { draft } | SpacePickerMode::Rename { draft, .. } => {
                        draft.push(ch);
                    }
                    SpacePickerMode::Browse => {}
                }
            }
            return consumed;
        } else {
            return 1;
        };
        match byte {
            0x1b | 0x03 => {
                picker.mode = SpacePickerMode::Browse;
                display.full_clear = true;
            }
            0x7f | 0x08 => match &mut picker.mode {
                SpacePickerMode::Create { draft } | SpacePickerMode::Rename { draft, .. } => {
                    draft.pop();
                }
                SpacePickerMode::Browse => {}
            },
            0x15 => match &mut picker.mode {
                SpacePickerMode::Create { draft } | SpacePickerMode::Rename { draft, .. } => {
                    draft.clear();
                }
                SpacePickerMode::Browse => {}
            },
            b'\r' | b'\n' => {
                let mode = mem::take(&mut picker.mode);
                if let Some(webview) = self.projection.layout_entity() {
                    match mode {
                        SpacePickerMode::Create { draft } if !draft.trim().is_empty() => {
                            self.commands.trigger(vmux_ecs::UiEvent {
                                page: webview,
                                payload: SpaceCreateRequest {
                                    name: draft.trim().to_owned(),
                                },
                            });
                            self.commands.entity(picker_entity).try_despawn();
                            display.modal_closed = true;
                        }
                        SpacePickerMode::Rename { space_id, draft } if !draft.trim().is_empty() => {
                            self.commands.trigger(vmux_ecs::UiEvent {
                                page: webview,
                                payload: SpaceRenameRequest {
                                    space_id,
                                    name: draft.trim().to_owned(),
                                },
                            });
                        }
                        _ => {}
                    }
                }
                display.full_clear = true;
            }
            0x20..=0x7e => match &mut picker.mode {
                SpacePickerMode::Create { draft } | SpacePickerMode::Rename { draft, .. } => {
                    draft.push(byte as char);
                }
                SpacePickerMode::Browse => {}
            },
            _ => {}
        }
        consumed
    }
}
