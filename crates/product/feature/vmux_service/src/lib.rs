#[cfg(feature = "host")]
pub use host::{
    AccountRelayCredential, AccountRelayCredentialIo, AuthorizationOutcome, AuthorizedDevice,
    DaemonBinary, DaemonIdentity, DeviceId, LaunchAgent, RemoteAuthorizationStore,
    RemoteAuthorizationStoreIo, RemoteExposure, RemoteExposureIo, RemotePaths, RuntimeHandoff,
    ServiceCliPlugin, ServicePaths, bundle, cleanup, cli, pairing, plugin, registry, runner,
    server, supervisor,
};
#[cfg(all(feature = "host", target_os = "macos"))]
pub use host::{launchd, sm_app_service};
pub use vmux_api::service as event;

#[cfg(feature = "host")]
#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;

pub mod remote;

#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod platform;
#[cfg(feature = "host")]
mod storage;
#[cfg(feature = "host")]
mod wake;
