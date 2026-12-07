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

struct OauthCallbackDriver;

impl OauthCallbackDriver {
    fn bind() -> Result<(std::net::TcpListener, String), String> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")
            .map_err(|error| format!("failed to bind OAuth callback: {error}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        let port = listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .port();
        Ok((listener, format!("http://127.0.0.1:{port}/callback")))
    }

    fn try_clone(listener: &std::net::TcpListener) -> Result<std::net::TcpListener, String> {
        listener.try_clone().map_err(|error| error.to_string())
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
        let mut request = String::new();
        let length = BufReader::new(&mut stream)
            .take(max_request_line_bytes + 1)
            .read_line(&mut request)
            .map_err(|error| format!("failed to read OAuth callback: {error}"))?;
        if length == 0 {
            return Ok(None);
        }
        if length as u64 > max_request_line_bytes || !request.ends_with('\n') {
            return Err("invalid OAuth callback".to_string());
        }
        Ok(Some((stream, request)))
    }

    fn write_response(stream: &mut TcpStream, response: &[u8]) {
        let _ = stream.write_all(response);
    }
}

impl OauthCallback {
    const MAX_REQUEST_LINE_BYTES: u64 = 16 * 1024;
    const READ_TIMEOUT: Duration = Duration::from_secs(5);
    const WAIT_TIMEOUT: Duration = Duration::from_secs(300);

    pub(crate) fn bind() -> Result<Self, String> {
        let (listener, redirect) = OauthCallbackDriver::bind()?;
        Ok(Self { listener, redirect })
    }

    pub(crate) fn try_clone(&self) -> Result<Self, String> {
        let listener = OauthCallbackDriver::try_clone(&self.listener)?;
        Ok(Self {
            listener,
            redirect: self.redirect.clone(),
        })
    }

    pub(crate) fn receive_once(&self, expected_state: &str) -> Result<Option<String>, String> {
        let Some((mut stream, request)) = OauthCallbackDriver::accept_and_read(
            &self.listener,
            Self::READ_TIMEOUT,
            Self::MAX_REQUEST_LINE_BYTES,
        )?
        else {
            return Ok(None);
        };
        let target = request
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .ok_or_else(|| "invalid OAuth callback".to_string())?;
        if target.split('?').next().unwrap_or(target) != "/callback" {
            OauthCallbackDriver::write_response(
                &mut stream,
                b"HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n",
            );
            return Ok(None);
        }
        let result = OauthCallbackTarget(target).parse_code(expected_state);
        let response = match result {
            Ok(_) => b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nAuthenticated. You may close this tab.".as_slice(),
            Err(_) => b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\nOAuth failed.".as_slice(),
        };
        OauthCallbackDriver::write_response(&mut stream, response);
        result.map(Some)
    }

    pub(crate) fn wait(self, expected_state: &str) -> Result<String, String> {
        let deadline = Instant::now() + Self::WAIT_TIMEOUT;
        loop {
            if let Some(code) = self.receive_once(expected_state)? {
                return Ok(code);
            }
            if Instant::now() >= deadline {
                return Err("OAuth authorization timed out".to_string());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

pub(crate) struct OauthCallbackTarget<'a>(pub(crate) &'a str);

impl OauthCallbackTarget<'_> {
    pub(crate) fn parse_code(&self, expected_state: &str) -> Result<String, String> {
        let url = Url::parse(&format!("http://127.0.0.1{}", self.0))
            .map_err(|error| format!("invalid OAuth callback: {error}"))?;
        let values: BTreeMap<_, _> = url.query_pairs().collect();
        let state = values
            .get("state")
            .ok_or_else(|| "OAuth callback omitted state".to_string())?;
        if state.as_ref() != expected_state {
            return Err("OAuth callback state did not match".to_string());
        }
        if let Some(error) = values.get("error") {
            return Err(values
                .get("error_description")
                .map(|description| description.to_string())
                .unwrap_or_else(|| error.to_string()));
        }
        values
            .get("code")
            .map(|code| code.to_string())
            .ok_or_else(|| "OAuth callback omitted authorization code".to_string())
    }
}
