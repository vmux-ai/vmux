use bevy::{prelude::*, window::WindowResized};
use bevy_cef::prelude::{Browsers, HostWindow};
use vmux_ecs::{DomainSet, PipelinePlugin, PresentSet};

use super::super::super::model::{ExtensionPopup, ExtensionWindowId};
use super::CloseRequest;

pub(super) struct SurfacePlugin;

impl Plugin for SurfacePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_systems(
                Update,
                close_resized
                    .in_set(DomainSet::Reconcile)
                    .run_if(on_message::<WindowResized>)
                    .run_if(any_with_component::<ExtensionPopup>),
            )
            .add_systems(PostUpdate, inject_sizing.in_set(PresentSet::Present));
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

fn close_resized(
    popups: Query<(Entity, &HostWindow, &ExtensionWindowId), With<ExtensionPopup>>,
    mut resized: MessageReader<WindowResized>,
    mut requests: MessageWriter<CloseRequest>,
    mut commands: Commands,
) {
    let windows: Vec<_> = resized.read().map(|event| event.window).collect();
    for (entity, host, id) in &popups {
        if windows.contains(&host.0) {
            requests.write(CloseRequest { window_id: id.0 });
            commands.trigger(vmux_browser::PopupHideRequest { webview: entity });
        }
    }
}
