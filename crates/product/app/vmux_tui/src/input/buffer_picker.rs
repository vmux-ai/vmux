use bevy_ecs::prelude::{Commands, Entity, MessageWriter, Query, With};
use bevy_ecs::system::SystemParam;
use vmux_ecs::Order;
use vmux_terminal::{DeletePasteBufferRequest, PasteBuffer, PasteBufferEntityRequest};

use crate::framework::{TuiKeyCode, TuiKeyEvent};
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
        for (entity, _) in &modals.settings_modals {
            self.commands.entity(entity).try_despawn();
        }
        for (entity, _) in &modals.navigators {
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
        delete_requests: &mut MessageWriter<DeletePasteBufferRequest>,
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
        let BufferPickerStep {
            consumed,
            close,
            paste: paste_entity,
            delete: delete_entity,
        } = BufferPickerStep::from((entities.as_slice(), bytes, &mut picker.selected));
        if let Some(entity) = paste_entity {
            paste_requests.write(PasteBufferEntityRequest { entity });
        }
        if let Some(entity) = delete_entity {
            delete_requests.write(DeletePasteBufferRequest { entity });
        }
        if close {
            self.commands.entity(modal_entity).try_despawn();
            display.modal_closed = true;
        }
        display.full_clear = true;
        Some(consumed)
    }
}

#[derive(Clone, Copy)]
struct BufferPickerStep {
    consumed: usize,
    close: bool,
    paste: Option<Entity>,
    delete: Option<Entity>,
}

impl From<(&[Entity], &[u8], &mut usize)> for BufferPickerStep {
    fn from((entities, bytes, selected): (&[Entity], &[u8], &mut usize)) -> Self {
        let (event, consumed) = Option::<(TuiKeyEvent, usize)>::from(RawKeyInput(bytes))
            .unwrap_or((TuiKeyEvent::from(TuiKeyCode::Esc), 1));
        let len = entities.len();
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
                paste = entities.get(*selected).copied();
                close = true;
            }
            TuiKeyCode::Delete => {
                delete = entities.get(*selected).copied();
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
                    delete = entities.get(*selected).copied();
                    if delete.is_some() {
                        *selected = selected.saturating_sub(1);
                    }
                }
                _ => {}
            },
        }
        Self {
            consumed,
            close,
            paste,
            delete,
        }
    }
}
