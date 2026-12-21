pub use vmux_api::session::{
    ApprovalRequest, ClientOpId, ConversationEvent, NewChatRequest, PromptRequest, RemoteApproval,
    RemoteEvent, RemoteMediaEntry, RemoteSession, RemoteStatus, SessionId,
};

#[cfg(not(target_os = "ios"))]
pub use exposure::RemoteExposure;
#[cfg(not(target_os = "ios"))]
pub(crate) use server::RemotePlugin;

#[cfg(not(target_os = "ios"))]
pub mod authorization;
#[cfg(not(target_os = "ios"))]
pub mod client_operation;
#[cfg(not(target_os = "ios"))]
mod exposure;
#[cfg(not(target_os = "ios"))]
pub mod pairing;
#[cfg(not(target_os = "ios"))]
pub mod quic;
#[cfg(not(target_os = "ios"))]
mod quic_dialer;
#[cfg(not(target_os = "ios"))]
pub mod server;
