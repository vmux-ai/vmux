use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::prelude::*;
use vmux_cef::prelude::HostWindow;
use vmux_ecs::input::PointerUpdated;
use vmux_ecs::{CascadeRemovePlugin, PointerSet};

use crate::cef::LayoutCef;
use crate::event::{ClampedSideSheetWidth, HEADER_HEIGHT_PX};
use crate::overlay::LayoutOverlayActive;
use crate::settings::LayoutSettings;
use crate::toggle::{LayoutHidden, LayoutTransition};
use vmux_contract::bookmark::BookmarkContextMenuActive;
pub use vmux_contract::layout::ZenPeek;

const EDGE_TRIGGER_PX: f32 = 8.0;
const HEADER_KEEP_PX: f32 = HEADER_HEIGHT_PX + 12.0;
const SIDE_SHEET_KEEP_PAD_PX: f32 = 16.0;

pub struct ZenPeekPlugin;

impl Plugin for ZenPeekPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CascadeRemovePlugin::<LayoutHidden, ZenPeek>::default())
            .add_message::<PointerUpdated>()
            .add_systems(Update, track.before(PointerSet::Route));
    }
}

fn track(
    mut events: PopulatedMessageReader<PointerUpdated>,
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
    settings: Query<&LayoutSettings>,
    mut commands: Commands,
) {
    let sheet_width = settings
        .iter()
        .next()
        .map(|s| ClampedSideSheetWidth::from(s.side_sheet.width).0)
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
        let next = if event.cancelled {
            ZenPeek {
                header: overlay_open && current.header,
                side_sheet: overlay_open && current.side_sheet,
            }
        } else if let Some(pos) = cursor {
            let header = if current.header {
                pos.y <= HEADER_KEEP_PX || overlay_open
            } else {
                pos.y <= EDGE_TRIGGER_PX
            };
            let side_sheet = if current.side_sheet {
                pos.x <= sheet_width + SIDE_SHEET_KEEP_PAD_PX || overlay_open
            } else {
                pos.x <= EDGE_TRIGGER_PX && pos.y > EDGE_TRIGGER_PX && !header
            };
            ZenPeek { header, side_sheet }
        } else {
            current
        };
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
    use bevy_math::Vec2;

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
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            ZenPeekPlugin,
        ));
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
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            ZenPeekPlugin,
        ));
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
