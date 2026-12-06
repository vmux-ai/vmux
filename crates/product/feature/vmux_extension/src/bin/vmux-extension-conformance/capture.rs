use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, ExitStatus};
use std::time::{Duration, Instant};

use super::{CHROMIUM_MAJOR, Capture, Observation, browser, fixture};

const MAX_CAPTURE_HEADER_BYTES: usize = 16 * 1024;
pub(super) const MAX_CAPTURE_BODY_BYTES: usize = 1024 * 1024;

pub(super) fn capture(
    target: &str,
    browser: &Path,
    diagnostics: &Path,
    extensions_root: &vmux_extension::Root,
) -> Result<Capture, String> {
    if target == "chrome" {
        browser::verify_chromium_major(browser)?;
    }
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|error| error.to_string())?;
    listener
        .set_nonblocking(true)
        .map_err(|error| error.to_string())?;
    let collector_token = uuid::Uuid::new_v4().to_string();
    let collector = format!(
        "http://{}/capture?token={collector_token}",
        listener.local_addr().map_err(|error| error.to_string())?
    );
    let temp = tempfile::Builder::new()
        .prefix("vc")
        .tempdir_in("/tmp")
        .map_err(|error| error.to_string())?;
    let extension = fixture::prepare_fixture(temp.path(), target, &collector)?;
    let stderr_path = temp.path().join("browser.stderr.log");
    let (mut command, vmux_home) = browser::build_browser_command(
        target,
        browser,
        temp.path(),
        &extension,
        &stderr_path,
        extensions_root,
    )?;
    let child = command
        .spawn()
        .map_err(|error| format!("failed to launch browser {}: {error}", browser.display()))?;
    let expected = if target == "vmux" { 2 } else { 1 };
    let timeout = if target == "vmux" {
        Duration::from_secs(50)
    } else {
        Duration::from_secs(30)
    };
    let captures = collect_captures(
        listener,
        child,
        expected,
        timeout,
        &stderr_path,
        &collector_token,
    );
    let service_result = vmux_home
        .as_deref()
        .map(browser::terminate_vmux_service)
        .transpose();
    let diagnostics_result =
        browser::persist_diagnostics(target, diagnostics, &stderr_path, vmux_home.as_deref());
    let mut errors = Vec::new();
    let captures = match captures {
        Ok(captures) => Some(captures),
        Err(error) => {
            errors.push(error);
            None
        }
    };
    if let Err(error) = service_result {
        errors.push(format!("service cleanup failed: {error}"));
    }
    if let Err(error) = diagnostics_result {
        errors.push(format!("diagnostics store failed: {error}"));
    }
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    let captures = captures.expect("captures exist when no errors were recorded");
    merge_captures(target, captures)
}

fn collect_captures(
    listener: TcpListener,
    mut child: Child,
    expected: usize,
    timeout: Duration,
    stderr_path: &Path,
    collector_token: &str,
) -> Result<Vec<Capture>, String> {
    let started = Instant::now();
    let mut captures = Vec::new();
    let mut failure = None;
    while captures.len() < expected {
        match listener.accept() {
            Ok((stream, _)) => match read_capture(stream, collector_token, started + timeout) {
                Ok(capture) => {
                    if let Some(error) = capture
                        .internal_observations
                        .iter()
                        .find(|observation| observation.key == "worker.error")
                        .map(|observation| observation.value.to_string())
                    {
                        failure = Some(format!("extension worker failed: {error}"));
                        break;
                    }
                    captures.push(capture);
                }
                Err(error) => {
                    failure = Some(error);
                    break;
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(error) => {
                failure = Some(error.to_string());
                break;
            }
        }
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            failure = Some(format!("browser exited before capture completed: {status}"));
            break;
        }
        if started.elapsed() >= timeout {
            failure = Some(format!(
                "capture timed out after {} seconds with {} of {expected} captures",
                timeout.as_secs(),
                captures.len(),
            ));
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let (status, stderr) = terminate_child(&mut child, stderr_path)?;
    if let Some(error) = failure {
        return Err(format!(
            "{error}; child status: {status}; stderr:\n{stderr}"
        ));
    }
    Ok(captures)
}

fn terminate_child(child: &mut Child, stderr_path: &Path) -> Result<(ExitStatus, String), String> {
    if child
        .try_wait()
        .map_err(|error| error.to_string())?
        .is_none()
    {
        child.kill().map_err(|error| error.to_string())?;
    }
    let status = child.wait().map_err(|error| error.to_string())?;
    let stderr = std::fs::read_to_string(stderr_path).unwrap_or_default();
    Ok((status, stderr))
}

fn read_capture(
    mut stream: TcpStream,
    collector_token: &str,
    deadline: Instant,
) -> Result<Capture, String> {
    let mut request = Vec::new();
    let mut buffer = [0u8; 8192];
    let (header_end, content_length) = loop {
        let read = read_capture_chunk(&mut stream, &mut buffer, deadline)?;
        if read == 0 {
            return Err("collector request ended before headers".into());
        }
        request.extend_from_slice(&buffer[..read]);
        if let Some(metadata) = capture_request_metadata(&request, collector_token)? {
            break metadata;
        }
    };
    while request.len() < header_end + content_length {
        let read = read_capture_chunk(&mut stream, &mut buffer, deadline)?;
        if read == 0 {
            return Err("collector request ended before body".into());
        }
        request.extend_from_slice(&buffer[..read]);
    }
    let capture = serde_json::from_slice(&request[header_end..header_end + content_length])
        .map_err(|error| error.to_string())?;
    stream
        .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        .map_err(|error| error.to_string())?;
    Ok(capture)
}

fn read_capture_chunk(
    stream: &mut TcpStream,
    buffer: &mut [u8],
    deadline: Instant,
) -> Result<usize, String> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err("collector request exceeded capture deadline".into());
    }
    stream
        .set_read_timeout(Some(remaining.min(Duration::from_secs(2))))
        .map_err(|error| error.to_string())?;
    stream.read(buffer).map_err(|error| error.to_string())
}

pub(super) fn capture_request_metadata(
    request: &[u8],
    collector_token: &str,
) -> Result<Option<(usize, usize)>, String> {
    let Some(header_end) = find_bytes(request, b"\r\n\r\n") else {
        if request.len() > MAX_CAPTURE_HEADER_BYTES {
            return Err("collector request headers exceed size limit".into());
        }
        return Ok(None);
    };
    if header_end > MAX_CAPTURE_HEADER_BYTES {
        return Err("collector request headers exceed size limit".into());
    }
    let headers = std::str::from_utf8(&request[..header_end]).map_err(|error| error.to_string())?;
    let request_line = headers
        .lines()
        .next()
        .ok_or("collector request line is missing")?;
    let expected_request = format!("POST /capture?token={collector_token} HTTP/1.1");
    if request_line != expected_request {
        return Err("collector request is not authorized".into());
    }
    let content_length = headers
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().ok())
                .flatten()
        })
        .ok_or("collector request has no content-length")?;
    if content_length > MAX_CAPTURE_BODY_BYTES {
        return Err("collector request body exceeds size limit".into());
    }
    Ok(Some((header_end + 4, content_length)))
}

pub(super) fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn merge_captures(target: &str, captures: Vec<Capture>) -> Result<Capture, String> {
    let mut observations = BTreeMap::new();
    let mut internal = BTreeMap::new();
    for capture in captures {
        if capture.chromium_major != CHROMIUM_MAJOR {
            return Err(format!(
                "capture reported Chromium {}, expected {}",
                capture.chromium_major, CHROMIUM_MAJOR
            ));
        }
        for observation in capture.observations {
            observations.insert(observation.key, observation.value);
        }
        for observation in capture.internal_observations {
            internal.insert(observation.key, observation.value);
        }
    }
    Ok(Capture {
        target: target.into(),
        chromium_major: CHROMIUM_MAJOR,
        observations: observations
            .into_iter()
            .map(|(key, value)| Observation { key, value })
            .collect(),
        internal_observations: internal
            .into_iter()
            .map(|(key, value)| Observation { key, value })
            .collect(),
    })
}
