use crate::protocol::{ApiRequest, ApiResponse, BridgeServerMessage, ExtensionApiError};

use super::super::bridge::BridgeAuthorization;
use super::super::capability::CapabilityMatrix;
use super::super::model::ExtensionModel;
use super::super::tabs::ExtensionTabs;
use super::super::windows::VirtualWindows;
use super::{BridgeOrder, BrokerRecords};

impl BrokerRecords<'_, '_> {
    pub(super) fn dispatch_api_request(
        &mut self,
        matrix: &CapabilityMatrix,
        request: ApiRequest,
        model: &ExtensionModel,
        virtual_windows: &mut VirtualWindows,
        authorization: &BridgeAuthorization,
        conformance_enabled: bool,
    ) -> BridgeServerMessage {
        if request.namespace == BridgeOrder::CONFORMANCE_NAMESPACE {
            if request.method == "snapshot" && conformance_enabled {
                return match serde_json::to_value(model) {
                    Ok(snapshot) => BridgeServerMessage::Response(ApiResponse::success(
                        request.request_id,
                        snapshot,
                    )),
                    Err(error) => BridgeServerMessage::Response(ApiResponse::failure(
                        request.request_id,
                        ExtensionApiError::new("serialization_failed", error.to_string()),
                    )),
                };
            }
            return BridgeServerMessage::Response(ApiResponse::failure(
                request.request_id,
                ExtensionApiError::new("unsupported_api", "reserved conformance API is disabled"),
            ));
        }
        if request.namespace == "windows" {
            return match virtual_windows.dispatch(&request, model, authorization) {
                Ok((result, _)) => {
                    BridgeServerMessage::Response(ApiResponse::success(request.request_id, result))
                }
                Err(error) => {
                    BridgeServerMessage::Response(ApiResponse::failure(request.request_id, error))
                }
            };
        }
        if matches!(
            (request.namespace.as_str(), request.method.as_str()),
            ("tabs", "query" | "get")
        ) {
            return match ExtensionTabs::from(model).dispatch(&request, authorization) {
                Ok(result) => {
                    BridgeServerMessage::Response(ApiResponse::success(request.request_id, result))
                }
                Err(error) => {
                    BridgeServerMessage::Response(ApiResponse::failure(request.request_id, error))
                }
            };
        }
        if matches!(
            (request.namespace.as_str(), request.method.as_str()),
            ("tabs", "create")
        ) {
            return match Self::create_page_request(&request) {
                Ok(stack_request) => {
                    self.stack.write(stack_request);
                    BridgeServerMessage::Response(ApiResponse::success(
                        request.request_id,
                        serde_json::Value::Null,
                    ))
                }
                Err(error) => {
                    BridgeServerMessage::Response(ApiResponse::failure(request.request_id, error))
                }
            };
        }
        Self::unsupported_capability_response(matrix, &request)
    }
}
