#![allow(clippy::too_many_arguments, clippy::type_complexity)]

#[cfg(feature = "approvals")]
pub use approval::{ApprovalPlugin, Grant, Grants, Remember, ScopeRequest, Scoped};
#[cfg(feature = "app")]
pub use host::AcpPlugin;
#[cfg(feature = "service")]
pub use service::AcpServicePlugin;
#[cfg(feature = "app")]
pub use session::AcpSessionId;
#[cfg(any(feature = "app", feature = "service"))]
pub use settings::{AcpAgentConfig, AgentSettings, AgentSettingsPlugin};

#[cfg(feature = "app")]
#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;

#[cfg(feature = "service")]
mod acp;
#[cfg(feature = "approvals")]
pub mod approval;
#[cfg(any(feature = "app", feature = "service"))]
pub mod executable;
#[cfg(feature = "app")]
mod host;
#[cfg(any(feature = "app", feature = "service"))]
mod platform;
#[cfg(feature = "app")]
mod policy;
#[cfg(feature = "service")]
mod remote;
#[cfg(feature = "service")]
mod remote_broker;
#[cfg(feature = "service")]
mod remote_media;
#[cfg(feature = "service")]
mod service;
#[cfg(feature = "app")]
mod session;
#[cfg(any(feature = "app", feature = "service"))]
pub mod settings;
