#[cfg(not(target_os = "ios"))]
pub use vmux_service::{Operations, Protocols, Remote};
pub use vmux_transport::service_contract::{
    AccountRelayAssertion, AuthorizedDevice, PairingInfo, PollRemoteAuthorizations,
    PrepareRemotePairing, PreparedRemotePairing, QueryRemotePairing, RelayCredentialSynced,
    RemoteAuthorizationsPolled, RemoteDeviceRevoked, RemoteExposureSaved, RemoteHostBootstrap,
    RemotePairingPrepared, RemotePairingQueried, RevokeRemoteDevice, SetRemoteExposure,
    SyncAccountRelayCredential,
};
