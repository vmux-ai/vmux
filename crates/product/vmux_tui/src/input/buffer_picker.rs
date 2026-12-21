use bevy::ecs::system::SystemParam;
use bevy::prelude::{Commands, Entity, MessageWriter, Query, With};
use vmux_ecs::Order;
use vmux_terminal::{DeletePasteBufferEntityRequest, PasteBuffer, PasteBufferEntityRequest};

use crate::framework::{TuiKeyCode, TuiKeyOps};
use crate::input::RawKeyInput;
use crate::session::{PasteBufferPickerModal, TuiDisplay, TuiModals};

#[derive(SystemParam)]
pub(crate) struct TuiBufferPicker<'w, 's> {
    pub(crate) pickers: Query<'w, 's, (Entity, &'static mut PasteBufferPickerModal)>,
    pub(crate) paste_buffers: Query<'w, 's, (Entity, &'static Order), With<PasteBuffer>>,
    pub(crate) commands: Commands<'w, 's>,
}

impl TuiBufferPicker<'_, '_> {
    pub(crate) fn close_all(&mut self) {
        for (entity, _) in &self.pickers {
            self.commands.entity(entity).try_despawn();
        }
    }

    pub(crate) fn open(&mut self, modals: &mut TuiModals, display: &mut TuiDisplay) {
        for (entity, _) in &modals.space_pickers {
            self.commands.entity(entity).try_despawn();
        }
        for (entity, _) in &modals.settings_modals.modals {
            self.commands.entity(entity).try_despawn();
        }
        for (entity, _) in &modals.navigators.p2().navigators {
            self.commands.entity(entity).try_despawn();
        }
        for (entity, _) in &modals.command_prompts {
            self.commands.entity(entity).try_despawn();
        }
        self.close_all();
        self.commands.spawn(PasteBufferPickerModal::default());
        display.full_clear = true;
    }

    pub(crate) fn handle_key(
        &mut self,
        bytes: &[u8],
        display: &mut TuiDisplay,
        paste_requests: &mut MessageWriter<PasteBufferEntityRequest>,
        delete_requests: &mut MessageWriter<DeletePasteBufferEntityRequest>,
    ) -> Option<usize> {
        let Ok((modal_entity, mut picker)) = self.pickers.single_mut() else {
            return None;
        };
        let mut ordered: Vec<(u32, Entity)> = self
            .paste_buffers
            .iter()
            .map(|(entity, order)| (order.0, entity))
            .collect();
        ordered.sort_by_key(|(order, _)| *order);
        let entities: Vec<Entity> = ordered.into_iter().map(|(_, entity)| entity).collect();
        let (consumed, close, paste_entity, delete_entity) =
            BufferPickerKeys(&entities).apply(bytes, &mut picker.selected);
        if let Some(entity) = paste_entity {
            paste_requests.write(PasteBufferEntityRequest { entity });
        }
        if let Some(entity) = delete_entity {
            delete_requests.write(DeletePasteBufferEntityRequest { entity });
        }
        if close {
            self.commands.entity(modal_entity).try_despawn();
            display.modal_closed = true;
        }
        display.full_clear = true;
        Some(consumed)
    }
}

struct BufferPickerKeys<'a>(&'a [Entity]);

impl BufferPickerKeys<'_> {
    fn apply(
        self,
        bytes: &[u8],
        selected: &mut usize,
    ) -> (usize, bool, Option<Entity>, Option<Entity>) {
        let (event, consumed) = RawKeyInput(bytes)
            .parse()
            .unwrap_or((TuiKeyOps::key(TuiKeyCode::Esc), 1));
        let len = self.0.len();
        if len > 0 && *selected >= len {
            *selected = len - 1;
        }
        let mut close = false;
        let mut paste = None;
        let mut delete = None;
        match event.code {
            TuiKeyCode::Esc => close = true,
            TuiKeyCode::Up => *selected = selected.saturating_sub(1),
            TuiKeyCode::Down if len > 0 => *selected = (*selected + 1).min(len - 1),
            TuiKeyCode::Enter => {
                paste = self.0.get(*selected).copied();
                close = true;
            }
            TuiKeyCode::Delete => {
                delete = self.0.get(*selected).copied();
                if delete.is_some() {
                    *selected = selected.saturating_sub(1);
                }
            }
            _ if event.ctrl && event.ch == Some('c') => close = true,
            _ => match event.ch {
                Some('q') => close = true,
                Some('k') => *selected = selected.saturating_sub(1),
                Some('j') if len > 0 => *selected = (*selected + 1).min(len - 1),
                Some('d' | 'x') => {
                    delete = self.0.get(*selected).copied();
                    if delete.is_some() {
                        *selected = selected.saturating_sub(1);
                    }
                }
                _ => {}
            },
        }
        (consumed, close, paste, delete)
    }
}
