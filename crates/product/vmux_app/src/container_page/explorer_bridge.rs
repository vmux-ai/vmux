use bevy_app::{App, Plugin};
use vmux_container::{
    HttpDraftRequest, HttpSendRequest, HttpSnapshot, HttpTabRequest, SqlDraftRequest,
    SqlRunRequest, SqlSnapshot,
};
use vmux_ecs::{UiEventMessagePlugin, UiStateMapPlugin};

use super::contract::{
    HttpExplorerDraftRequest, HttpExplorerSendRequest, HttpExplorerTabRequest, HttpExplorerUiState,
    SqlExplorerDraftRequest, SqlExplorerRunRequest, SqlExplorerUiState,
};

pub(super) struct ExplorerEventBridgePlugin;

impl Plugin for ExplorerEventBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiStateMapPlugin::<HttpSnapshot, HttpExplorerUiState>::default(),
            UiStateMapPlugin::<SqlSnapshot, SqlExplorerUiState>::default(),
            UiEventMessagePlugin::<HttpExplorerDraftRequest, HttpDraftRequest> {
                map: |target, p| HttpDraftRequest {
                    target,
                    method: p.method.clone(),
                    url: p.url.clone(),
                    headers_text: p.headers_text.clone(),
                    body: p.body.clone(),
                },
            },
            UiEventMessagePlugin::<HttpExplorerSendRequest, HttpSendRequest> {
                map: |target, p| HttpSendRequest {
                    target,
                    method: p.method.clone(),
                    url: p.url.clone(),
                    headers_text: p.headers_text.clone(),
                    body: p.body.clone(),
                },
            },
            UiEventMessagePlugin::<HttpExplorerTabRequest, HttpTabRequest> {
                map: |target, p| HttpTabRequest {
                    target,
                    request_tab: p.request_tab,
                    response_tab: p.response_tab,
                },
            },
            UiEventMessagePlugin::<SqlExplorerDraftRequest, SqlDraftRequest> {
                map: |target, p| SqlDraftRequest {
                    target,
                    connection: p.connection.clone(),
                    query: p.query.clone(),
                },
            },
            UiEventMessagePlugin::<SqlExplorerRunRequest, SqlRunRequest> {
                map: |target, p| SqlRunRequest {
                    target,
                    connection: p.connection.clone(),
                    query: p.query.clone(),
                },
            },
        ));
    }
}
