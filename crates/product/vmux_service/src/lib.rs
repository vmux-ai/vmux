#[cfg(feature = "host")]
pub use host::plugin::ServicePlugin;
#[cfg(feature = "host")]
pub use host::{
    AccountRelayCredential, AccountRelayCredentialIo, AuthorizationOutcome, AuthorizedDevice,
    DaemonBinary, DaemonIdentity, DeviceId, LaunchAgent, PlistXmlFn, RemoteAuthorizationStore,
    RemoteAuthorizationStoreIo, RemoteExposure, RemoteExposureIo, RemotePaths, RuntimeHandoff,
    ServiceCliPlugin, ServicePaths, bundle, cleanup, cli, pairing, plugin, registry, runner,
    server, supervisor,
};
#[cfg(feature = "host")]
pub use platform::sm_app_service;
#[cfg(feature = "host")]
pub use storage::pairing::ServiceEnvConfig;
pub use vmux_api::service as event;

#[cfg(feature = "host")]
#[vmux_manifest::manifest("vmux.ron")]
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
