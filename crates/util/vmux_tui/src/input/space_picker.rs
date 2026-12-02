use bevy_cef::prelude::UiInput;
use vmux_api::space::SpaceAttachRequest;

use crate::session::{TuiDisplay, TuiModals};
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
        let ui = projection.layout_ui().unwrap_or_default();
        let spaces = &ui.spaces.spaces;
        let len = spaces.len();
        let consumed = match bytes {
            [0x1b, b'[' | b'O', b'A', ..] => {
                if len > 0 {
                    picker.selected = (picker.selected + len - 1) % len;
                }
                3
            }
            [0x1b, b'[' | b'O', b'B', ..] => {
                if len > 0 {
                    picker.selected = (picker.selected + 1) % len;
                }
                3
            }
            [0x1b] | [b'q'] => {
                self.commands.entity(picker_entity).despawn();
                display.full_clear = true;
                1
            }
            [b'k'] | [0x10] => {
                if len > 0 {
                    picker.selected = (picker.selected + len - 1) % len;
                }
                1
            }
            [b'j'] | [0x0e] => {
                if len > 0 {
                    picker.selected = (picker.selected + 1) % len;
                }
                1
            }
            [b'\r'] | [b'\n'] => {
                if let Some(space) = spaces.get(picker.selected)
                    && let Some(webview) = projection.layout_entity()
                {
                    self.commands.trigger(UiInput {
                        webview,
                        payload: SpaceAttachRequest {
                            space_id: space.id.clone(),
                        },
                    });
                }
                self.commands.entity(picker_entity).despawn();
                display.full_clear = true;
                1
            }
            _ => 1,
        };
        Some(consumed)
    }
}
