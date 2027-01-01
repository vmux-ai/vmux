use bevy_app::prelude::*;
use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_math::prelude::*;
use bevy_window::WindowResized;
use bevy_window::prelude::*;
use vmux_cef::prelude::{
    Browsers, HostWindow, WebviewWindowed, execute_js, has_browser, hide_child_window,
    host_in_child_window, nudge_windowed_repaint, resize_browser, set_windowed_corner_radius,
    set_windowed_focus, set_windowed_hidden,
};
use vmux_contract::browser::{PopupBounds, PopupHideRequest, PopupScriptRequest, PopupWebview};
use vmux_flex::prelude::LayoutSystems;

pub struct PopupWebviewsPlugin;

impl Plugin for PopupWebviewsPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_non_send::<Browsers>() {
            app.insert_non_send(Browsers::default());
        }
        app.add_message::<WindowResized>().add_systems(
            PostUpdate,
            present
                .in_set(crate::BrowserOverlaySet)
                .after(LayoutSystems::Layout),
        );
        app.add_observer(hide).add_observer(script);
    }
}

fn hide(
    request: On<PopupHideRequest>,
    browsers: NonSend<Browsers>,
    popups: Query<(), With<PopupWebview>>,
) {
    let entity = request.event_target();
    if popups.contains(entity) {
        hide_child_window(&browsers, &entity);
    }
}

fn script(
    request: On<PopupScriptRequest>,
    browsers: NonSend<Browsers>,
    popups: Query<(), With<PopupWebview>>,
) {
    let entity = request.event_target();
    if popups.contains(entity) {
        execute_js(&browsers, &entity, &request.event().script);
    }
}

#[derive(Component)]
pub struct PopupPresented;

fn present(
    browsers: NonSend<Browsers>,
    popups: Query<
        (Entity, &PopupBounds, &HostWindow, Has<PopupPresented>),
        (
            With<PopupWebview>,
            With<vmux_contract::WindowOverlay>,
            With<WebviewWindowed>,
        ),
    >,
    windows: Query<&Window>,
    mut resized: MessageReader<WindowResized>,
    mut commands: Commands,
) {
    let resized_windows: Vec<_> = resized.read().map(|event| event.window).collect();
    for (entity, bounds, host, presented) in &popups {
        if resized_windows.contains(&host.0) {
            continue;
        }
        let Ok(window) = windows.get(host.0) else {
            continue;
        };
        if !has_browser(&browsers, entity) {
            continue;
        }
        let scale = window.resolution.scale_factor();
        resize_browser(
            &browsers,
            &entity,
            Vec2::new(bounds.width, bounds.height),
            scale,
        );
        set_windowed_corner_radius(&browsers, &entity, 14.0 * scale, scale, true);
        if !host_in_child_window(
            &browsers,
            &entity,
            bounds.left as f64,
            bounds.top as f64,
            bounds.width as f64,
            bounds.height as f64,
        ) {
            continue;
        }
        set_windowed_hidden(&browsers, &entity, false);
        if presented {
            continue;
        }
        set_windowed_focus(&browsers, &entity, true);
        nudge_windowed_repaint(&browsers, &entity);
        commands.entity(entity).insert(PopupPresented);
    }
}
