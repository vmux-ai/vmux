use vmux_ecs::SequenceCounter;

use crate::protocol::{ApiRequest, ApiResponse, BridgeServerMessage, ExtensionApiError};

use super::super::bridge::{ExtensionBridge, ExtensionBridgeServer};
use super::super::capability::CapabilityMatrix;
use super::super::model::ExtensionModel;
use super::super::windows::VirtualWindows;
use super::{BridgeOrder, BrokerRecords, ExtensionEnvironment};

impl BrokerRecords<'_, '_> {
    pub(super) fn handle_api_request(
        &mut self,
        server: &ExtensionBridgeServer,
        session: (&str, u64),
        request: ApiRequest,
        context: (&ExtensionModel, &CapabilityMatrix),
        order_sequence: &mut SequenceCounter<BridgeOrder>,
        virtual_windows: &mut VirtualWindows,
    ) {
        let (extension_id, session_id) = session;
        let (model, matrix) = context;
        let request_id = request.request_id.clone();
        let bridge = ExtensionBridge(server);
        if let Err(error) = Self::authorize_api_request(server, extension_id, &request, model) {
            let response = BridgeServerMessage::Response(ApiResponse::failure(request_id, error));
            if let Err(error) = bridge.send_to_session(extension_id, session_id, response) {
                bevy::log::warn!("failed to send extension bridge response: {error}");
            }
            return;
        }
        let Some(authorization) = bridge.authorization(extension_id) else {
            Self::send_fatal_to_session(
                server,
                extension_id,
                session_id,
                "unauthorized_extension",
                "extension authorization is unavailable",
            );
            return;
        };
        if let Some(response) = self.cached_response(extension_id, &request_id) {
            if let Err(error) = bridge.send_to_session(extension_id, session_id, response) {
                bevy::log::warn!("failed to send cached extension bridge response: {error}");
            }
            return;
        }
        if self.has_seen(extension_id, session_id, &request_id) {
            let duplicate = BridgeServerMessage::Response(ApiResponse::failure(
                request_id,
                ExtensionApiError::new("duplicate_request", "duplicate bridge request id"),
            ));
            if let Err(error) = bridge.send_to_session(extension_id, session_id, duplicate) {
                bevy::log::warn!("failed to send extension bridge response: {error}");
            }
            return;
        }
        let seen_order = vmux_ecs::GlobalSequenceMut(&mut order_sequence).next();
        self.record_seen(extension_id, session_id, request_id.clone(), seen_order);
        let response = self.dispatch_api_request(
            matrix,
            request,
            model,
            virtual_windows,
            authorization,
            ExtensionEnvironment::conformance_enabled(),
        );
        let cache_order = vmux_ecs::GlobalSequenceMut(&mut order_sequence).next();
        self.record_cached_response(extension_id, request_id, response.clone(), cache_order);
        if let Err(error) = bridge.send_to_session(extension_id, session_id, response) {
            bevy::log::warn!("failed to send extension bridge response: {error}");
        }
    }

    pub(super) fn send_fatal_to_session(
        server: &ExtensionBridgeServer,
        extension_id: &str,
        session_id: u64,
        code: &str,
        message: &str,
    ) {
        if let Err(error) = ExtensionBridge(server).send_to_session(
            extension_id,
            session_id,
            BridgeServerMessage::Fatal(ExtensionApiError::new(code, message)),
        ) {
            bevy::log::warn!("failed to send extension bridge error: {error}");
        }
    }
}
