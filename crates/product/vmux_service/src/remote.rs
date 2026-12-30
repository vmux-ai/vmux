pub use vmux_api::session::{
    ApprovalRequest, ClientOpId, ConversationEvent, NewChatRequest, PromptRequest, RemoteApproval,
    RemoteEvent, RemoteMediaEntry, RemoteSession, RemoteStatus, SessionId,
};

#[cfg(feature = "host")]
pub use exposure::RemoteExposure;
#[cfg(feature = "host")]
pub(crate) use server::RemotePlugin;

#[cfg(feature = "host")]
pub mod authorization;
#[cfg(feature = "host")]
pub mod client_operation;
#[cfg(feature = "host")]
mod exposure;
#[cfg(feature = "host")]
pub mod pairing;
#[cfg(feature = "host")]
pub mod quic;
#[cfg(feature = "host")]
mod quic_dialer;
#[cfg(feature = "host")]
pub mod server;
