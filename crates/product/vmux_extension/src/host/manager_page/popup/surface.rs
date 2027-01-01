use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::WindowResized;
use vmux_cef::prelude::{Browsers, HostWindow, execute_js};
use vmux_contract::browser::{PopupHideRequest, WebviewLoadCompleted};
use vmux_ecs::{DomainSet, PipelinePlugin, PresentSet};

use super::super::super::model::{ExtensionPopup, ExtensionWindowId};
use super::CloseRequest;

pub(super) struct SurfacePlugin;

impl Plugin for SurfacePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_systems(Update, close_resized.in_set(DomainSet::Reconcile))
            .add_systems(PostUpdate, inject_sizing.in_set(PresentSet::Present));
    }
}

fn inject_sizing(
    mut events: PopulatedMessageReader<WebviewLoadCompleted>,
    popups: Query<&ExtensionWindowId, With<ExtensionPopup>>,
    browsers: NonSend<Browsers>,
) {
    for event in events.read() {
        let Ok(id) = popups.get(event.webview) else {
            continue;
        };
        let mut script = format!("globalThis.__vmuxPopupWindowId = {};\n", id.0);
        script.push_str(include_str!("../popup_sizing.js"));
        execute_js(&browsers, &event.webview, &script);
    }
}

fn close_resized(
    popups: Query<(Entity, &HostWindow, &ExtensionWindowId), With<ExtensionPopup>>,
    mut resized: PopulatedMessageReader<WindowResized>,
    mut requests: MessageWriter<CloseRequest>,
    mut commands: Commands,
) {
    let windows: Vec<_> = resized.read().map(|event| event.window).collect();
    for (entity, host, id) in &popups {
        if windows.contains(&host.0) {
            requests.write(CloseRequest { window_id: id.0 });
            commands.trigger(PopupHideRequest { webview: entity });
        }
    }
}
