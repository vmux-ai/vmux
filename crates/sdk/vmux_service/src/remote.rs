pub use vmux_api::session::{
    ApprovalRequest, ClientOpId, ConversationEvent, NewChatRequest, PromptRequest, RemoteApproval,
    RemoteEvent, RemoteMediaEntry, RemoteSession, RemoteStatus, SessionId,
};

#[cfg(feature = "host")]
pub use authorization::{
    AccountRelayCredential, AccountRelayCredentialIo, AuthorizationOutcome, AuthorizedDevice,
    RemoteAuthorizationStore, RemoteAuthorizationStoreIo,
};
#[cfg(feature = "host")]
pub use exposure::RemoteExposure;
#[cfg(feature = "host")]
pub use pairing::{PairingInfo, PersistedRelay, PreparedPairing, Relay};
#[cfg(feature = "host")]
pub use quic::Rejection;
#[cfg(feature = "host")]
pub(crate) use server::RemotePlugin;

#[cfg(feature = "host")]
pub(crate) mod authorization;
#[cfg(feature = "host")]
pub(crate) mod client_operation;
#[cfg(feature = "host")]
mod exposure;
#[cfg(feature = "host")]
pub(crate) mod pairing;
#[cfg(feature = "host")]
pub(crate) mod quic;
#[cfg(feature = "host")]
mod quic_dialer;
#[cfg(feature = "host")]
pub(crate) mod server;
