pub use vmux_api::session::{
    ApprovalRequest, ClientOpId, ConversationEvent, NewChatRequest, PromptRequest, RemoteApproval,
    RemoteEvent, RemoteMediaEntry, RemoteSession, RemoteStatus, SessionId,
};

#[cfg(host)]
pub use exposure::RemoteExposure;
#[cfg(host)]
pub(crate) use server::RemotePlugin;

#[cfg(host)]
pub mod authorization;
#[cfg(host)]
pub mod client_operation;
#[cfg(host)]
mod exposure;
#[cfg(host)]
pub mod pairing;
#[cfg(host)]
pub mod quic;
#[cfg(host)]
mod quic_dialer;
#[cfg(host)]
pub mod server;
