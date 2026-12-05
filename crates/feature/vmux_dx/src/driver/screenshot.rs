#[cfg(target_os = "macos")]
pub(crate) use macos::MacosCapture;
#[cfg(target_os = "macos")]
pub(crate) use mcp::McpClient;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
mod mcp;
