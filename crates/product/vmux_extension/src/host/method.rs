use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::protocol::{ApiRequest, ExtensionApiError};

use super::AccessSet;
use super::bridge::BridgeAuthorization;
use super::capability::CapabilityMatrix;
pub use super::method_plugin::ExtensionMethodPlugin;
use super::{DrainBridgeSet, SyncWindowsSet};

pub(crate) struct ExtensionMethodRuntimePlugin;

impl Plugin for ExtensionMethodRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                ExtensionApiSet::Ingress,
                ExtensionApiSet::IngressFlush,
                ExtensionApiSet::Decode,
                ExtensionApiSet::DecodeFlush,
                ExtensionApiSet::Handle,
                ExtensionApiSet::HandleFlush,
                ExtensionApiSet::Reply,
            )
                .chain()
                .in_set(DrainBridgeSet)
                .after(AccessSet)
                .after(SyncWindowsSet),
        )
        .add_systems(Update, ApplyDeferred.in_set(ExtensionApiSet::IngressFlush))
        .add_systems(
            Update,
            reject_unsupported
                .in_set(ExtensionApiSet::Decode)
                .run_if(any_with_component::<ExtensionCall>),
        )
        .add_systems(Update, ApplyDeferred.in_set(ExtensionApiSet::DecodeFlush))
        .add_systems(Update, ApplyDeferred.in_set(ExtensionApiSet::HandleFlush));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) enum ExtensionApiSet {
    Ingress,
    IngressFlush,
    Decode,
    DecodeFlush,
    Handle,
    HandleFlush,
    Reply,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct ExtensionCall {
    pub(crate) extension_id: String,
    pub(crate) session_id: u64,
    pub(crate) request: ApiRequest,
    pub(crate) authorization: BridgeAuthorization,
    pub(crate) conformance_enabled: bool,
    pub(crate) send_to_bridge: bool,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct ExtensionResponse(pub(crate) Result<Value, ExtensionApiError>);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtensionMethodRegistration {
    pub namespace: &'static str,
    pub method: &'static str,
}

pub trait ExtensionMethod: Component + DeserializeOwned {
    const NAMESPACE: &'static str;
    const METHOD: &'static str;
    const POSITIONAL_FIELDS: &'static [&'static str] = &[];
    const INVALID_ARGUMENT_CODE: &'static str = "invalid_arguments";
    const REGISTRATION: ExtensionMethodRegistration = ExtensionMethodRegistration {
        namespace: Self::NAMESPACE,
        method: Self::METHOD,
    };
}

fn reject_unsupported(
    requests: Populated<
        (Entity, &ExtensionCall),
        (Added<ExtensionCall>, Without<ExtensionResponse>),
    >,
    registrations: Query<&ExtensionMethodRegistration>,
    matrix: Option<Single<&CapabilityMatrix>>,
    mut commands: Commands,
) {
    for (entity, pending) in &requests {
        let request = &pending.request;
        if registrations
            .iter()
            .any(|entry| entry.namespace == request.namespace && entry.method == request.method)
        {
            continue;
        }
        let error = if request.namespace == super::broker::CONFORMANCE_NAMESPACE {
            ExtensionApiError::from(("unsupported_api", "reserved conformance API is disabled"))
        } else if let Some(matrix) = matrix.as_deref() {
            ExtensionApiError::from((*matrix, request))
        } else {
            ExtensionApiError::from((
                "unsupported_api",
                format!("{}.{} is not supported", request.namespace, request.method),
            ))
        };
        commands
            .entity(entity)
            .insert(ExtensionResponse(Err(error)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::ExtensionCallerContext;
    use serde::Deserialize;
    use serde_json::json;

    #[crate::method("alpha.ping")]
    #[derive(Component, Clone, Debug, Default, Deserialize)]
    #[serde(default)]
    struct AlphaPingMethod {
        label: String,
    }

    #[crate::method("beta.pong", positional)]
    #[derive(Component, Clone, Debug, Deserialize)]
    struct BetaPongMethod {
        code: i32,
    }

    fn handle_alpha(
        requests: Query<(Entity, &AlphaPingMethod), Added<AlphaPingMethod>>,
        mut commands: Commands,
    ) {
        for (entity, method) in &requests {
            commands.entity(entity).insert(ExtensionResponse(Ok(json!({
                "handled": "alpha",
                "label": method.label,
            }))));
        }
    }

    fn handle_beta(
        requests: Query<(Entity, &BetaPongMethod), Added<BetaPongMethod>>,
        mut commands: Commands,
    ) {
        for (entity, method) in &requests {
            commands.entity(entity).insert(ExtensionResponse(Ok(json!({
                "handled": "beta",
                "code": method.code,
            }))));
        }
    }

    fn dispatch(
        app: &mut App,
        namespace: &str,
        method: &str,
        arguments: Value,
    ) -> Result<Value, ExtensionApiError> {
        let entity = app
            .world_mut()
            .spawn(ExtensionCall {
                extension_id: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
                session_id: 1,
                request: ApiRequest {
                    request_id: "req-1".into(),
                    namespace: namespace.into(),
                    method: method.into(),
                    arguments,
                    caller_context: ExtensionCallerContext::ServiceWorker {
                        extension_id: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
                        context_id: "ctx".into(),
                        url: None,
                    },
                },
                authorization: BridgeAuthorization::default(),
                conformance_enabled: false,
                send_to_bridge: false,
            })
            .id();
        app.update();
        let response = app
            .world()
            .get::<ExtensionResponse>(entity)
            .expect("extension response")
            .0
            .clone();
        app.world_mut().entity_mut(entity).despawn();
        response
    }

    #[test]
    fn separate_apps_only_dispatch_their_own_registered_extension_methods() {
        let mut alpha_app = App::new();
        alpha_app
            .add_plugins((
                ExtensionMethodRuntimePlugin,
                ExtensionMethodPlugin::<AlphaPingMethod>::default(),
                ExtensionMethodPlugin::<AlphaPingMethod>::default(),
            ))
            .add_systems(Update, handle_alpha.in_set(ExtensionApiSet::Handle));

        let mut beta_app = App::new();
        beta_app
            .add_plugins((
                ExtensionMethodRuntimePlugin,
                ExtensionMethodPlugin::<BetaPongMethod>::default(),
            ))
            .add_systems(Update, handle_beta.in_set(ExtensionApiSet::Handle));

        assert_eq!(
            alpha_app
                .world_mut()
                .query::<&ExtensionMethodRegistration>()
                .iter(alpha_app.world())
                .count(),
            1
        );

        let alpha_ok = dispatch(&mut alpha_app, "alpha", "ping", json!([{ "label": "hi" }]))
            .expect("alpha_app handles alpha.ping");
        assert_eq!(alpha_ok, json!({ "handled": "alpha", "label": "hi" }));

        let alpha_err = dispatch(&mut alpha_app, "beta", "pong", json!([42]))
            .expect_err("alpha_app rejects beta.pong");
        assert_eq!(alpha_err.code, "unsupported_api");

        let beta_ok = dispatch(&mut beta_app, "beta", "pong", json!([42]))
            .expect("beta_app handles beta.pong");
        assert_eq!(beta_ok, json!({ "handled": "beta", "code": 42 }));

        let beta_err = dispatch(&mut beta_app, "alpha", "ping", json!([{ "label": "hi" }]))
            .expect_err("beta_app rejects alpha.ping");
        assert_eq!(beta_err.code, "unsupported_api");
    }
}
