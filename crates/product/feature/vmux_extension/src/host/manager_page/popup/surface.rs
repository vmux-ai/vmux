use bevy::{prelude::*, window::WindowResized};
use bevy_cef::prelude::{Browsers, HostWindow, WebviewWindowed};
use vmux_ecs::overlay::WindowOverlay;
use vmux_flex::prelude::LayoutSystems;

use super::super::super::model::{ExtensionPopup, ExtensionWindowId};
use super::{CloseRequest, ExtensionPopupBounds, ExtensionPopupPresented};

pub(super) struct SurfacePlugin;

impl Plugin for SurfacePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, inject_sizing.after(vmux_browser::BrowserLoadSet))
            .add_systems(
                PostUpdate,
                present
                    .in_set(vmux_browser::BrowserOverlaySet)
                    .after(LayoutSystems::Layout),
            );
    }
}

fn inject_sizing(
    mut events: MessageReader<vmux_browser::WebviewLoadCompleted>,
    popups: Query<&ExtensionWindowId, With<ExtensionPopup>>,
    browsers: NonSend<Browsers>,
) {
    for event in events.read() {
        let Ok(id) = popups.get(event.webview) else {
            continue;
        };
        let mut script = format!("globalThis.__vmuxPopupWindowId = {};\n", id.0);
        script.push_str(include_str!("../popup_sizing.js"));
        browsers.execute_js(&event.webview, &script);
    }
}

fn present(
    browsers: NonSend<Browsers>,
    popups: Query<
        (
            Entity,
            &ExtensionPopupBounds,
            Option<&HostWindow>,
            Option<&ExtensionWindowId>,
            Has<ExtensionPopupPresented>,
        ),
        (
            With<ExtensionPopup>,
            With<WindowOverlay>,
            With<WebviewWindowed>,
        ),
    >,
    windows: Query<&Window>,
    focused_window: vmux_layout::window::FocusedWindow,
    mut resized: MessageReader<WindowResized>,
    mut commands: Commands,
) {
    let resized_windows = resized.read().map(|event| event.window).collect::<Vec<_>>();
    if !resized_windows.is_empty() {
        for (entity, _, host, id, _) in &popups {
            if host.is_some_and(|host| resized_windows.contains(&host.0))
                && let Some(id) = id
            {
                commands.write_message(CloseRequest { window_id: id.0 });
                browsers.hide_child_window(&entity);
            }
        }
        return;
    }
    for (entity, bounds, host_window, _, presented) in &popups {
        let window_entity = host_window.map(|host| host.0).or(focused_window.entity());
        let Some(window_entity) = window_entity else {
            continue;
        };
        let Ok(window) = windows.get(window_entity) else {
            continue;
        };
        if !browsers.has_browser(entity) {
            continue;
        }
        let scale = window.resolution.scale_factor();
        browsers.resize(&entity, Vec2::new(bounds.width, bounds.height), scale);
        browsers.set_windowed_corner_radius(&entity, 14.0 * scale, scale, true);
        if !browsers.host_in_child_window(
            &entity,
            bounds.left as f64,
            bounds.top as f64,
            bounds.width as f64,
            bounds.height as f64,
        ) {
            continue;
        }
        browsers.set_windowed_hidden(&entity, false);
        if presented {
            continue;
        }
        browsers.set_windowed_focus(&entity, true);
        browsers.nudge_windowed_repaint(&entity);
        commands.entity(entity).insert(ExtensionPopupPresented);
    }
}
