use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use bevy::prelude::Component;
use url::Url;

#[derive(Component)]
pub(crate) struct OauthCallback {
    pub(super) listener: std::net::TcpListener,
    pub(crate) redirect: String,
}

pub(crate) struct OauthCallbackDriver;

impl OauthCallbackDriver {
    const MAX_REQUEST_LINE_BYTES: u64 = 16 * 1024;
    const READ_TIMEOUT: Duration = Duration::from_secs(5);
    const WAIT_TIMEOUT: Duration = Duration::from_secs(300);

    pub(crate) fn bind() -> Result<OauthCallback, String> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")
            .map_err(|error| format!("failed to bind OAuth callback: {error}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        let port = listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .port();
        Ok(OauthCallback {
            listener,
            redirect: format!("http://127.0.0.1:{port}/callback"),
        })
    }

    pub(crate) fn try_clone(callback: &OauthCallback) -> Result<OauthCallback, String> {
        let listener: &std::net::TcpListener = &callback.listener;
        let listener = listener.try_clone().map_err(|error| error.to_string())?;
        Ok(OauthCallback {
            listener,
            redirect: callback.redirect.clone(),
        })
    }

    fn accept_and_read(
        listener: &std::net::TcpListener,
        read_timeout: Duration,
        max_request_line_bytes: u64,
    ) -> Result<Option<(TcpStream, String)>, String> {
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
            .take(max_request_line_bytes + 1)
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
        if length as u64 > max_request_line_bytes || !raw.ends_with(b"\n") {
            Self::write_response(
                &mut stream,
                b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n",
            );
            return Ok(None);
        }
        let Ok(request) = String::from_utf8(raw) else {
            Self::write_response(
                &mut stream,
                b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n",
            );
            return Ok(None);
        };
        Ok(Some((stream, request)))
    }

    fn write_response(stream: &mut TcpStream, response: &[u8]) {
        let _ = stream.write_all(response);
    }

    pub(crate) fn receive_once(
        callback: &OauthCallback,
        expected_state: &str,
    ) -> Result<Option<String>, String> {
        let listener: &std::net::TcpListener = &callback.listener;
        let Some((mut stream, request)) =
            Self::accept_and_read(listener, Self::READ_TIMEOUT, Self::MAX_REQUEST_LINE_BYTES)?
        else {
            return Ok(None);
        };
        let Some(target) = request
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
        else {
            Self::write_response(
                &mut stream,
                b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n",
            );
            return Ok(None);
        };
        if target.split('?').next().unwrap_or(target) != "/callback" {
            Self::write_response(
                &mut stream,
                b"HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n",
            );
            return Ok(None);
        }
        if !OauthCallbackTarget(target).has_matching_state(expected_state) {
            Self::write_response(
                &mut stream,
                b"HTTP/1.1 400 Bad Request\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nOAuth failed.",
            );
            return Ok(None);
        }
        let result = OauthCallbackTarget(target).parse_code(expected_state);
        let response = match result {
            Ok(_) => b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nAuthenticated. You may close this tab.".as_slice(),
            Err(_) => b"HTTP/1.1 400 Bad Request\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nOAuth failed.".as_slice(),
        };
        Self::write_response(&mut stream, response);
        result.map(Some)
    }

    pub(crate) fn wait(callback: OauthCallback, expected_state: &str) -> Result<String, String> {
        let deadline = Instant::now() + Self::WAIT_TIMEOUT;
        loop {
            if let Some(code) = Self::receive_once(&callback, expected_state)? {
                return Ok(code);
            }
            if Instant::now() >= deadline {
                return Err("Authentication timed out".to_string());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    pub(crate) fn wait_cancelled(
        cancelled: &std::sync::atomic::AtomicBool,
        duration: Duration,
    ) -> Result<(), String> {
        let deadline = Instant::now() + duration;
        loop {
            if cancelled.load(std::sync::atomic::Ordering::Acquire) {
                return Err("Authentication cancelled".to_string());
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(());
            }
            std::thread::sleep(remaining.min(Duration::from_millis(50)));
        }
    }
}

pub(crate) struct OauthCallbackTarget<'a>(pub(crate) &'a str);

impl OauthCallbackTarget<'_> {
    fn has_matching_state(self, expected_state: &str) -> bool {
        let Ok(parsed) = Url::parse(&format!("http://127.0.0.1{}", self.0)) else {
            return false;
        };
        parsed
            .query_pairs()
            .any(|(key, value)| key == "state" && value == expected_state)
    }

    pub(crate) fn parse_code(self, expected_state: &str) -> Result<String, String> {
        let parsed = Url::parse(&format!("http://127.0.0.1{}", self.0))
            .map_err(|_| "invalid OAuth callback".to_string())?;
        let params: BTreeMap<String, String> = parsed.query_pairs().into_owned().collect();
        if let Some(error) = params.get("error") {
            return Err(params
                .get("error_description")
                .cloned()
                .unwrap_or_else(|| format!("OAuth denied: {error}")));
        }
        let state = params
            .get("state")
            .ok_or_else(|| "OAuth callback state is missing".to_string())?;
        if state != expected_state {
            return Err("OAuth callback state mismatch".to_string());
        }
        params
            .get("code")
            .filter(|code| !code.is_empty())
            .cloned()
            .ok_or_else(|| "OAuth callback code is missing".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_utf8_probe_is_ignored_without_aborting_oauth_listener() {
        let callback = OauthCallbackDriver::bind().unwrap();
        let addr = callback.listener.local_addr().unwrap();

        let mut probe = TcpStream::connect(addr).unwrap();
        probe.write_all(b"\x16\x03\x01\x00\x05\xff\xff\n").unwrap();
        probe.flush().unwrap();
        assert_eq!(OauthCallbackDriver::receive_once(&callback, "s1"), Ok(None));

        let mut valid = TcpStream::connect(addr).unwrap();
        valid
            .write_all(b"GET /callback?code=abc123&state=s1 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .unwrap();
        valid.flush().unwrap();
        assert_eq!(
            OauthCallbackDriver::receive_once(&callback, "s1"),
            Ok(Some("abc123".to_string()))
        );
    }
}
