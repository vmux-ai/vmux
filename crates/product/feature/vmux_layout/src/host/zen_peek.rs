use bevy::prelude::*;
use bevy_cef::prelude::HostWindow;
use vmux_ecs::PointerSet;
use vmux_input::PointerUpdated;

use crate::cef::LayoutCef;
use crate::event::{HEADER_HEIGHT_PX, SideSheetResizeEvent};
use crate::overlay::LayoutOverlayActive;
use crate::settings::LayoutSettings;
use crate::toggle::{LayoutHidden, LayoutTransition};
use vmux_ecs::bookmark::BookmarkContextMenuActive;

pub struct ZenPeekPlugin;

impl Plugin for ZenPeekPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PointerUpdated>()
            .add_systems(Update, (retire, track).chain().before(PointerSet::Route));
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ZenPeek {
    pub header: bool,
    pub side_sheet: bool,
}

impl ZenPeek {
    pub const EDGE_TRIGGER_PX: f32 = 8.0;
    pub const HEADER_KEEP_PX: f32 = HEADER_HEIGHT_PX + 12.0;
    pub const SIDE_SHEET_KEEP_PAD_PX: f32 = 16.0;

    pub fn next_state(
        self,
        cursor: Option<Vec2>,
        cancelled: bool,
        side_sheet_width: f32,
        overlay_open: bool,
    ) -> Self {
        if cancelled {
            return Self {
                header: overlay_open && self.header,
                side_sheet: overlay_open && self.side_sheet,
            };
        }
        let Some(pos) = cursor else {
            return self;
        };
        let header = if self.header {
            pos.y <= Self::HEADER_KEEP_PX || overlay_open
        } else {
            pos.y <= Self::EDGE_TRIGGER_PX
        };
        let side_sheet = if self.side_sheet {
            pos.x <= side_sheet_width + Self::SIDE_SHEET_KEEP_PAD_PX || overlay_open
        } else {
            pos.x <= Self::EDGE_TRIGGER_PX && pos.y > Self::EDGE_TRIGGER_PX && !header
        };
        Self { header, side_sheet }
    }
}

fn retire(
    mut removed: RemovedComponents<LayoutHidden>,
    peeks: Query<(), With<ZenPeek>>,
    mut commands: Commands,
) {
    for window in removed.read() {
        if peeks.contains(window) {
            commands.entity(window).remove::<ZenPeek>();
        }
    }
}

fn track(
    mut events: MessageReader<PointerUpdated>,
    mut windows: Query<
        (&Window, Option<&mut ZenPeek>),
        (With<LayoutHidden>, Without<LayoutTransition>),
    >,
    overlays: Query<
        &HostWindow,
        (
            With<LayoutCef>,
            Or<(With<LayoutOverlayActive>, With<BookmarkContextMenuActive>)>,
        ),
    >,
    settings: Option<Res<LayoutSettings>>,
    mut commands: Commands,
) {
    let sheet_width = settings
        .as_deref()
        .map(|s| SideSheetResizeEvent::live(s.side_sheet.width).clamped())
        .unwrap_or(crate::event::SIDE_SHEET_WIDTH_PX);
    for event in events.read() {
        let Ok((window, peek)) = windows.get_mut(event.window) else {
            continue;
        };
        let scale = window.resolution.scale_factor();
        let cursor = if scale.is_finite() && scale > 0.0 {
            event.position_px.map(|p| p / scale)
        } else {
            None
        };
        let overlay_open = overlays.iter().any(|host| host.0 == event.window);
        let current = peek.as_deref().copied().unwrap_or_default();
        let next = current.next_state(cursor, event.cancelled, sheet_width, overlay_open);
        if next == current {
            continue;
        }
        if let Some(mut peek) = peek {
            *peek = next;
        } else if next.header || next.side_sheet {
            commands.entity(event.window).insert(next);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pointer_move(window: Entity, sequence: u64, x: f32, y: f32) -> PointerUpdated {
        PointerUpdated {
            native_token: 0,
            capture_owner: None,
            window,
            position_px: Some(Vec2::new(x, y)),
            buttons: Default::default(),
            previous_buttons: Default::default(),
            sequence,
            motion: true,
            cancelled: false,
            modifiers: None,
            press_sequence: 0,
            press_position_px: None,
            press_modifiers: None,
        }
    }

    #[test]
    fn zen_peek_reveals_header_on_top_edge_and_hides_below_band() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, ZenPeekPlugin));
        let window = app
            .world_mut()
            .spawn((Window::default(), LayoutHidden))
            .id();
        app.world_mut()
            .write_message(pointer_move(window, 1, 200.0, 4.0));
        app.update();
        assert_eq!(
            app.world().get::<ZenPeek>(window),
            Some(&ZenPeek {
                header: true,
                side_sheet: false,
            })
        );
        app.world_mut()
            .write_message(pointer_move(window, 2, 200.0, 50.0));
        app.update();
        assert!(app.world().get::<ZenPeek>(window).unwrap().header);
        app.world_mut()
            .write_message(pointer_move(window, 3, 200.0, 140.0));
        app.update();
        assert!(!app.world().get::<ZenPeek>(window).unwrap().header);
    }

    #[test]
    fn zen_peek_reveals_side_sheet_on_left_edge_and_retires_when_exiting_zen() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, ZenPeekPlugin));
        let window = app
            .world_mut()
            .spawn((Window::default(), LayoutHidden))
            .id();
        app.world_mut()
            .write_message(pointer_move(window, 1, 3.0, 200.0));
        app.update();
        assert_eq!(
            app.world().get::<ZenPeek>(window),
            Some(&ZenPeek {
                header: false,
                side_sheet: true,
            })
        );
        app.world_mut().entity_mut(window).remove::<LayoutHidden>();
        app.update();
        assert!(app.world().get::<ZenPeek>(window).is_none());
    }
}
