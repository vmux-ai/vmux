use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use bevy::prelude::Component;
use url::Url;
use vmux_ecs::time::{Clock, ClockOps};
use vmux_job::Job;

const MAX_REQUEST_LINE_BYTES: u64 = 16 * 1024;
const READ_TIMEOUT: Duration = Duration::from_secs(5);
const WAIT_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Component)]
pub(crate) struct OauthCallback {
    pub(super) listener: Arc<std::net::TcpListener>,
    pub(crate) redirect: String,
}

#[derive(Clone)]
pub(crate) struct BindOauthCallback;

impl Job for BindOauthCallback {
    type Output = Result<OauthCallback, String>;

    fn run(self) -> Self::Output {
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
            listener: Arc::new(listener),
            redirect: format!("http://127.0.0.1:{port}/callback"),
        })
    }
}

#[derive(Clone)]
struct ReceiveOauthCallback {
    listener: Arc<std::net::TcpListener>,
    expected_state: String,
}

impl ReceiveOauthCallback {
    fn read_request_line(stream: &mut TcpStream) -> Result<Option<String>, String> {
        stream
            .set_nonblocking(false)
            .map_err(|error| error.to_string())?;
        stream
            .set_read_timeout(Some(READ_TIMEOUT))
            .map_err(|error| error.to_string())?;
        let mut raw = Vec::new();
        let length = match BufReader::new(&mut *stream)
            .take(MAX_REQUEST_LINE_BYTES + 1)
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
        if length as u64 > MAX_REQUEST_LINE_BYTES || !raw.ends_with(b"\n") {
            let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n");
            return Ok(None);
        }
        let Ok(request) = String::from_utf8(raw) else {
            let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n");
            return Ok(None);
        };
        Ok(Some(request))
    }
}

impl Job for ReceiveOauthCallback {
    type Output = Result<Option<String>, String>;

    fn run(self) -> Self::Output {
        let mut stream = match self.listener.accept() {
            Ok((stream, _)) => stream,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return Ok(None),
            Err(error) => return Err(format!("OAuth callback failed: {error}")),
        };
        let Some(request) = Self::read_request_line(&mut stream)? else {
            return Ok(None);
        };
        let Some(target) = request
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
        else {
            let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n");
            return Ok(None);
        };
        if target.split('?').next().unwrap_or(target) != "/callback" {
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n");
            return Ok(None);
        }
        if !OauthCallbackTarget(target).has_matching_state(&self.expected_state) {
            let _ = stream.write_all(
                b"HTTP/1.1 400 Bad Request\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nOAuth failed.",
            );
            return Ok(None);
        }
        let result = OauthCallbackTarget(target).parse_code(&self.expected_state);
        let response = match result {
            Ok(_) => b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nAuthenticated. You may close this tab.".as_slice(),
            Err(_) => b"HTTP/1.1 400 Bad Request\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nOAuth failed.".as_slice(),
        };
        let _ = stream.write_all(response);
        result.map(Some)
    }
}

pub(crate) struct OauthCallbackPoller {
    callback: OauthCallback,
}

impl TryFrom<&OauthCallback> for OauthCallbackPoller {
    type Error = String;

    fn try_from(callback: &OauthCallback) -> Result<Self, Self::Error> {
        Ok(Self {
            callback: OauthCallback {
                listener: Arc::clone(&callback.listener),
                redirect: callback.redirect.clone(),
            },
        })
    }
}

impl From<OauthCallback> for OauthCallbackPoller {
    fn from(callback: OauthCallback) -> Self {
        Self { callback }
    }
}

impl OauthCallbackPoller {
    pub(crate) fn bind() -> Result<OauthCallback, String> {
        BindOauthCallback.run()
    }

    pub(crate) fn receive_once(&self, expected_state: &str) -> Result<Option<String>, String> {
        ReceiveOauthCallback {
            listener: Arc::clone(&self.callback.listener),
            expected_state: expected_state.to_string(),
        }
        .run()
    }

    pub(crate) fn wait(self, expected_state: &str) -> Result<String, String> {
        let clock = Clock::real();
        let deadline = ClockOps(&clock).now() + WAIT_TIMEOUT;
        loop {
            if let Some(code) = self.receive_once(expected_state)? {
                return Ok(code);
            }
            if ClockOps(&clock).now() >= deadline {
                return Err("Authentication timed out".to_string());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

pub(crate) struct CancelledWait {
    pub(crate) duration: Duration,
}

impl CancelledWait {
    pub(crate) fn run(self, cancelled: &AtomicBool) -> Result<(), String> {
        let clock = Clock::real();
        let deadline = ClockOps(&clock).now() + self.duration;
        loop {
            if cancelled.load(Ordering::Acquire) {
                return Err("Authentication cancelled".to_string());
            }
            let remaining = deadline.saturating_duration_since(ClockOps(&clock).now());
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
        let callback = OauthCallbackPoller::bind().unwrap();
        let addr = callback.listener.local_addr().unwrap();
        let poller = OauthCallbackPoller::from(callback);

        let mut probe = TcpStream::connect(addr).unwrap();
        probe.write_all(b"\x16\x03\x01\x00\x05\xff\xff\n").unwrap();
        probe.flush().unwrap();
        assert_eq!(poller.receive_once("s1"), Ok(None));

        let mut valid = TcpStream::connect(addr).unwrap();
        valid
            .write_all(b"GET /callback?code=abc123&state=s1 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .unwrap();
        valid.flush().unwrap();
        assert_eq!(poller.receive_once("s1"), Ok(Some("abc123".to_string())));
    }
}
