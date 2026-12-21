#[cfg(all(feature = "service", not(target_os = "ios")))]
pub(crate) mod acp;
#[cfg(all(feature = "app", not(target_os = "ios")))]
pub(crate) mod approval;
#[cfg(all(feature = "service", not(target_os = "ios")))]
pub(crate) mod broker;
#[cfg(all(feature = "service", not(target_os = "ios")))]
pub(crate) mod catalog;
#[cfg(all(feature = "app", not(target_os = "ios")))]
pub(crate) mod codex;
#[cfg(all(feature = "app", not(target_os = "ios")))]
pub(crate) mod conversation;
#[cfg(all(feature = "app", not(target_os = "ios")))]
pub(crate) mod fs;
#[cfg(all(feature = "app", not(target_os = "ios")))]
pub(crate) mod mcp;
#[cfg(all(feature = "app", not(target_os = "ios")))]
pub(crate) mod package;
#[cfg(all(feature = "service", not(target_os = "ios")))]
pub(crate) mod remote;
#[cfg(all(feature = "service", not(target_os = "ios")))]
pub(crate) mod remote_file;
#[cfg(all(feature = "service", not(target_os = "ios")))]
pub(crate) mod remote_task;
#[cfg(all(feature = "service", not(target_os = "ios")))]
pub(crate) mod service;
#[cfg(all(feature = "service", not(target_os = "ios")))]
mod service_connection;
