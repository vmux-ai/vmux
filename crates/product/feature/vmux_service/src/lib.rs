#[cfg(not(target_os = "ios"))]
pub use host::{
    AccountRelayCredential, AccountRelayCredentialIo, AuthorizationOutcome, AuthorizedDevice,
    DaemonBinary, DaemonIdentity, DeviceId, LaunchAgent, RemoteAuthorizationStore,
    RemoteAuthorizationStoreIo, RemoteExposure, RemoteExposureIo, RemotePaths, RuntimeHandoff,
    ServiceCliPlugin, ServicePaths, bundle, cleanup, cli, pairing, plugin, registry, runner,
    server, supervisor,
};
#[cfg(target_os = "macos")]
pub use host::{launchd, sm_app_service};
pub use vmux_api::service as event;

#[cfg(not(target_os = "ios"))]
#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;

pub mod remote;

#[cfg(not(target_os = "ios"))]
mod driver;
#[cfg(not(target_os = "ios"))]
mod host;
#[cfg(not(target_os = "ios"))]
mod platform;
