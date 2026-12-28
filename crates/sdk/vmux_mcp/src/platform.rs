use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod other;

#[derive(Clone, Copy)]
pub(crate) struct OpenedExternalUrl(pub(crate) ());

#[derive(Clone, Copy)]
pub(crate) struct ClearedFallbackOauthCredentials(pub(crate) ());

#[derive(Clone, Copy)]
pub(crate) struct OauthCallbackBind(pub(crate) ());

pub(crate) struct BoundOauthCallback(pub(crate) Arc<TcpListener>, pub(crate) String);

impl TryFrom<OauthCallbackBind> for BoundOauthCallback {
    type Error = String;

    fn try_from(_: OauthCallbackBind) -> Result<Self, Self::Error> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|error| format!("failed to bind OAuth callback: {error}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        let port = listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .port();
        Ok(Self(
            Arc::new(listener),
            format!("http://127.0.0.1:{port}/callback"),
        ))
    }
}

pub(crate) struct OauthCallbackExchange<'a, F> {
    pub(crate) listener: &'a TcpListener,
    pub(crate) read_timeout: Duration,
    pub(crate) max_bytes: u64,
    pub(crate) handle: F,
}

pub(crate) struct OauthCallbackOutcome(pub(crate) Option<String>);

impl<F> TryFrom<OauthCallbackExchange<'_, F>> for OauthCallbackOutcome
where
    F: FnOnce(&str) -> (Result<Option<String>, String>, &'static [u8]),
{
    type Error = String;

    fn try_from(input: OauthCallbackExchange<'_, F>) -> Result<Self, Self::Error> {
        let mut stream = match input.listener.accept() {
            Ok((stream, _)) => stream,
            Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(Self(None)),
            Err(error) => return Err(format!("OAuth callback failed: {error}")),
        };
        stream
            .set_nonblocking(false)
            .map_err(|error| error.to_string())?;
        stream
            .set_read_timeout(Some(input.read_timeout))
            .map_err(|error| error.to_string())?;
        let mut raw = Vec::new();
        let length = match BufReader::new(&mut stream)
            .take(input.max_bytes + 1)
            .read_until(b'\n', &mut raw)
        {
            Ok(length) => length,
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::WouldBlock
                        | ErrorKind::TimedOut
                        | ErrorKind::UnexpectedEof
                        | ErrorKind::ConnectionReset
                        | ErrorKind::ConnectionAborted
                ) =>
            {
                return Ok(Self(None));
            }
            Err(error) => return Err(format!("failed to read OAuth callback: {error}")),
        };
        if length == 0 {
            return Ok(Self(None));
        }
        let bad = b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n";
        if length as u64 > input.max_bytes || !raw.ends_with(b"\n") {
            let _ = stream.write_all(bad);
            return Ok(Self(None));
        }
        let Ok(request) = String::from_utf8(raw) else {
            let _ = stream.write_all(bad);
            return Ok(Self(None));
        };
        let (result, response) = (input.handle)(&request);
        let _ = stream.write_all(response);
        result.map(Self)
    }
}
