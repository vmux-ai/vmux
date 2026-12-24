use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

#[cfg(target_os = "linux")]
pub(crate) use linux::Platform;
#[cfg(target_os = "macos")]
pub(crate) use macos::Platform;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) use other::Platform;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod other;

pub(crate) trait McpPlatform {
    fn open_external_url(url: &str) -> Result<(), String>;

    fn clear_fallback_oauth_credentials(path: &Path);

    fn bind_oauth_callback() -> Result<(Arc<TcpListener>, String), String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|error| format!("failed to bind OAuth callback: {error}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        let port = listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .port();
        Ok((
            Arc::new(listener),
            format!("http://127.0.0.1:{port}/callback"),
        ))
    }

    fn handle_oauth_callback(
        listener: &TcpListener,
        read_timeout: Duration,
        max_bytes: u64,
        handle: impl FnOnce(&str) -> (Result<Option<String>, String>, &'static [u8]),
    ) -> Result<Option<String>, String> {
        let mut stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return Ok(None),
            Err(error) => return Err(format!("OAuth callback failed: {error}")),
        };
        stream
            .set_nonblocking(false)
            .map_err(|error| error.to_string())?;
        stream
            .set_read_timeout(Some(read_timeout))
            .map_err(|error| error.to_string())?;
        let mut raw = Vec::new();
        let length = match BufReader::new(&mut stream)
            .take(max_bytes + 1)
            .read_until(b'\n', &mut raw)
        {
            Ok(length) => length,
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::UnexpectedEof
                        | std::io::ErrorKind::ConnectionReset
                        | std::io::ErrorKind::ConnectionAborted
                ) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(format!("failed to read OAuth callback: {error}")),
        };
        if length == 0 {
            return Ok(None);
        }
        let bad = b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n";
        if length as u64 > max_bytes || !raw.ends_with(b"\n") {
            let _ = stream.write_all(bad);
            return Ok(None);
        }
        let Ok(request) = String::from_utf8(raw) else {
            let _ = stream.write_all(bad);
            return Ok(None);
        };
        let (result, response) = handle(&request);
        let _ = stream.write_all(response);
        result
    }
}
