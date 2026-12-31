#[cfg(all(feature = "ecs", not(target_os = "ios")))]
pub use contract::{Operations, Protocols, Remote};
#[cfg(feature = "host")]
pub use host::plugin::ServicePlugin;
#[cfg(feature = "host")]
pub use host::{
    AccountRelayCredential, AccountRelayCredentialIo, AppBundle, AuthorizationOutcome,
    AuthorizedDevice, Backend, ControlDeliveryTarget, Daemon, DaemonBinary, DaemonIdentity,
    DeviceId, EMBEDDED_AGENT_PLIST, ExitSignal, LaunchAgent, LegacyRegistrations, PairingInfo,
    PersistedRelay, PlistXmlFn, PreparedPairing, RegistrationError, RegistrationStep, Relay,
    RemoteAuthorizationStore, RemoteAuthorizationStoreIo, RemoteExposure, RemoteExposureIo,
    RemotePaths, ReplaceOutcome, RequiresRegistrationFn, RuntimeHandoff, ServicePaths, SmError,
    SocketListener, TrustedDesktop, WakeDrivenRunner,
};
#[cfg(feature = "host")]
pub use platform::sm_app_service::{AppService, Status as AppServiceStatus};
#[cfg(feature = "host")]
pub use storage::pairing::EnvConfig;
pub use vmux_api::service as event;

#[cfg(feature = "host")]
#[vmux_manifest::manifest("vmux.ron")]
pub(crate) struct Feature;

pub mod remote;

#[cfg(all(feature = "ecs", not(target_os = "ios")))]
mod contract;
#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod platform;
#[cfg(feature = "host")]
mod storage;
#[cfg(feature = "host")]
mod wake;
