use std::collections::BTreeMap;
use std::net::TcpListener;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::Duration;

use bevy_ecs::prelude::Component;
use url::Url;
use vmux_ecs::time::{Clock, Instant};

use crate::platform::{
    BoundOauthCallback, OauthCallbackBind, OauthCallbackExchange, OauthCallbackOutcome,
};

const MAX_REQUEST_LINE_BYTES: u64 = 16 * 1024;
const READ_TIMEOUT: Duration = Duration::from_secs(5);
const WAIT_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Component)]
pub(crate) struct OauthCallback {
    pub(super) listener: Arc<TcpListener>,
    pub(crate) redirect: String,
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

impl TryFrom<()> for OauthCallback {
    type Error = String;

    fn try_from((): ()) -> Result<Self, Self::Error> {
        let BoundOauthCallback(listener, redirect) =
            BoundOauthCallback::try_from(OauthCallbackBind(()))?;
        Ok(Self { listener, redirect })
    }
}

pub(crate) struct OauthCallbackPoll(pub(crate) Option<String>);

impl TryFrom<(&OauthCallbackPoller, &str)> for OauthCallbackPoll {
    type Error = String;

    fn try_from(
        (poller, expected_state): (&OauthCallbackPoller, &str),
    ) -> Result<Self, Self::Error> {
        let outcome = OauthCallbackOutcome::try_from(OauthCallbackExchange {
            listener: &poller.callback.listener,
            read_timeout: READ_TIMEOUT,
            max_bytes: MAX_REQUEST_LINE_BYTES,
            handle: |request: &str| {
                let bad = b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n".as_slice();
                let Some(target) = request
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                else {
                    return (Ok(None), bad);
                };
                if target.split('?').next().unwrap_or(target) != "/callback" {
                    return (
                        Ok(None),
                        b"HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n".as_slice(),
                    );
                }
                let has_matching_state = Url::parse(&format!("http://127.0.0.1{target}"))
                    .is_ok_and(|parsed| {
                        parsed
                            .query_pairs()
                            .any(|(key, value)| key == "state" && value == expected_state)
                    });
                if !has_matching_state {
                    return (
                        Ok(None),
                        b"HTTP/1.1 400 Bad Request\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nOAuth failed."
                            .as_slice(),
                    );
                }
                let result =
                    OauthCallbackCode::try_from((OauthCallbackTarget(target), expected_state))
                        .map(|code| code.0);
                let response = match result {
                    Ok(_) => b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nAuthenticated. You may close this tab.".as_slice(),
                    Err(_) => b"HTTP/1.1 400 Bad Request\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nOAuth failed.".as_slice(),
                };
                (result.map(Some), response)
            },
        })?;
        Ok(Self(outcome.0))
    }
}

impl TryFrom<(OauthCallbackPoller, &str)> for OauthCallbackCode {
    type Error = String;

    fn try_from(
        (poller, expected_state): (OauthCallbackPoller, &str),
    ) -> Result<Self, Self::Error> {
        let clock = Clock::default();
        let deadline = Instant::from(&*clock) + WAIT_TIMEOUT;
        loop {
            if let Some(code) = OauthCallbackPoll::try_from((&poller, expected_state))?.0 {
                return Ok(Self(code));
            }
            if Instant::from(&*clock) >= deadline {
                return Err("Authentication timed out".to_string());
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
}

pub(crate) struct CancelledWait {
    pub(crate) duration: Duration,
}

#[derive(Debug)]
pub(crate) struct CancelledWaitDone;

impl TryFrom<(CancelledWait, &AtomicBool)> for CancelledWaitDone {
    type Error = String;

    fn try_from((wait, cancelled): (CancelledWait, &AtomicBool)) -> Result<Self, Self::Error> {
        let clock = Clock::default();
        let deadline = Instant::from(&*clock) + wait.duration;
        loop {
            if cancelled.load(Ordering::Acquire) {
                return Err("Authentication cancelled".to_string());
            }
            let remaining = deadline.saturating_duration_since(Instant::from(&*clock));
            if remaining.is_zero() {
                return Ok(Self);
            }
            thread::sleep(remaining.min(Duration::from_millis(50)));
        }
    }
}

pub(crate) struct OauthCallbackTarget<'a>(pub(crate) &'a str);

pub(crate) struct OauthCallbackCode(pub(crate) String);

impl TryFrom<(OauthCallbackTarget<'_>, &str)> for OauthCallbackCode {
    type Error = String;

    fn try_from(
        (target, expected_state): (OauthCallbackTarget<'_>, &str),
    ) -> Result<Self, Self::Error> {
        let parsed = Url::parse(&format!("http://127.0.0.1{}", target.0))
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
            .map(Self)
            .ok_or_else(|| "OAuth callback code is missing".to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::net::TcpStream;

    use super::*;

    #[test]
    fn non_utf8_probe_is_ignored_without_aborting_oauth_listener() {
        let callback = OauthCallback::try_from(()).unwrap();
        let addr = callback.listener.local_addr().unwrap();
        let poller = OauthCallbackPoller::from(callback);

        let mut probe = TcpStream::connect(addr).unwrap();
        probe.write_all(b"\x16\x03\x01\x00\x05\xff\xff\n").unwrap();
        probe.flush().unwrap();
        assert_eq!(
            OauthCallbackPoll::try_from((&poller, "s1")).map(|poll| poll.0),
            Ok(None)
        );

        let mut valid = TcpStream::connect(addr).unwrap();
        valid
            .write_all(b"GET /callback?code=abc123&state=s1 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .unwrap();
        valid.flush().unwrap();
        assert_eq!(
            OauthCallbackCode::try_from((poller, "s1")).map(|code| code.0),
            Ok("abc123".to_string())
        );
    }
}
