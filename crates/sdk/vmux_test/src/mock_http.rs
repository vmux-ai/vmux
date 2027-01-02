use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use bevy_tasks::{IoTaskPool, Task, TaskPool, block_on};
use vmux_time::{Clock, Instant};

#[derive(Clone, Default)]
pub struct MockHttpRequests {
    shared: Arc<(Mutex<VecDeque<String>>, Condvar)>,
}

struct PushedMockHttpRequest;

impl From<(&MockHttpRequests, String)> for PushedMockHttpRequest {
    fn from((requests, request): (&MockHttpRequests, String)) -> Self {
        let (lock, ready) = &*requests.shared;
        lock.lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push_back(request);
        ready.notify_one();
        Self
    }
}

pub struct ReceivedMockHttpRequest(pub String);

impl TryFrom<(&MockHttpRequests, Duration)> for ReceivedMockHttpRequest {
    type Error = &'static str;

    fn try_from((requests, timeout): (&MockHttpRequests, Duration)) -> Result<Self, Self::Error> {
        let clock = Clock::default();
        let deadline = &*clock + timeout;
        let (lock, ready) = &*requests.shared;
        let mut queue = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        loop {
            if let Some(request) = queue.pop_front() {
                return Ok(Self(request));
            }
            let remaining = deadline.saturating_duration_since(Instant::from(&*clock));
            if remaining.is_zero() {
                return Err("mock HTTP request timed out");
            }
            let (next, _) = ready
                .wait_timeout(queue, remaining)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            queue = next;
        }
    }
}

struct MockHttpListener {
    listener: TcpListener,
    addr: SocketAddr,
}

impl Default for MockHttpListener {
    fn default() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock HTTP listener");
        let addr = listener.local_addr().expect("mock HTTP local addr");
        listener
            .set_nonblocking(true)
            .expect("configure non-blocking mock HTTP listener");
        Self { listener, addr }
    }
}

struct MockHttpRequest(String);

impl From<&mut TcpStream> for MockHttpRequest {
    fn from(stream: &mut TcpStream) -> Self {
        let mut bytes = Vec::new();
        while !bytes.ends_with(b"\r\n\r\n") {
            let mut byte = [0u8];
            stream
                .read_exact(&mut byte)
                .expect("read mock HTTP request header");
            bytes.push(byte[0]);
            assert!(
                bytes.len() <= 16384,
                "mock HTTP request headers exceed bound"
            );
        }
        let header_text = String::from_utf8(bytes).expect("mock HTTP headers utf-8");
        let content_length = header_text
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, value)| value.trim().parse::<usize>().ok())
            .unwrap_or(0);
        if content_length == 0 {
            return Self(header_text);
        }
        assert!(
            content_length <= 65536,
            "mock HTTP request body exceeds bound"
        );
        let mut body = vec![0u8; content_length];
        stream
            .read_exact(&mut body)
            .expect("read mock HTTP request body");
        let mut full = header_text;
        full.push_str(&String::from_utf8_lossy(&body));
        Self(full)
    }
}

struct MockHttpWorker {
    listener: TcpListener,
    replies: Vec<String>,
    stopped: Arc<AtomicBool>,
    requests: MockHttpRequests,
}

struct MockHttpWorkerGuard {
    stopped: Arc<AtomicBool>,
    worker: Option<Task<()>>,
}

impl From<MockHttpWorker> for MockHttpWorkerGuard {
    fn from(worker: MockHttpWorker) -> Self {
        let stopped = Arc::clone(&worker.stopped);
        let task = IoTaskPool::get_or_init(TaskPool::new).spawn(async move {
            for reply in worker.replies {
                let mut stream = loop {
                    if worker.stopped.load(Ordering::Acquire) {
                        return;
                    }
                    match worker.listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(error) if error.kind() == ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(1));
                        }
                        Err(error) => panic!("mock HTTP accept failed: {error}"),
                    }
                };
                stream
                    .set_nonblocking(false)
                    .expect("configure blocking mock HTTP stream");
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .expect("configure mock HTTP read timeout");
                stream
                    .set_write_timeout(Some(Duration::from_secs(2)))
                    .expect("configure mock HTTP write timeout");
                let request = MockHttpRequest::from(&mut stream).0;
                let _ = PushedMockHttpRequest::from((&worker.requests, request));
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        Self {
            stopped,
            worker: Some(task),
        }
    }
}

impl Drop for MockHttpWorkerGuard {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            block_on(worker);
        }
    }
}

pub struct MockHttpServer {
    _worker: MockHttpWorkerGuard,
    pub base_url: String,
    pub url: String,
    pub requests: MockHttpRequests,
}

impl From<(&str, Vec<String>)> for MockHttpServer {
    fn from((path, replies): (&str, Vec<String>)) -> Self {
        let MockHttpListener { listener, addr } = MockHttpListener::default();
        let base_url = format!("http://{addr}");
        let url = if path.starts_with('/') {
            format!("{base_url}{path}")
        } else if path.is_empty() {
            base_url.clone()
        } else {
            format!("{base_url}/{path}")
        };
        let requests = MockHttpRequests::default();
        let _worker = MockHttpWorkerGuard::from(MockHttpWorker {
            listener,
            replies,
            stopped: Arc::new(AtomicBool::new(false)),
            requests: requests.clone(),
        });
        Self {
            _worker,
            base_url,
            url,
            requests,
        }
    }
}

pub struct MockHttpReply(pub String);

impl From<(u16, &str, &[(&str, &str)])> for MockHttpReply {
    fn from((status, body, headers): (u16, &str, &[(&str, &str)])) -> Self {
        let mut response = format!(
            "HTTP/1.1 {status} fixture\r\nContent-Length: {}\r\nConnection: close\r\n",
            body.len()
        );
        for (name, value) in headers {
            response.push_str(name);
            response.push_str(": ");
            response.push_str(value);
            response.push_str("\r\n");
        }
        response.push_str("\r\n");
        response.push_str(body);
        Self(response)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpStream;

    use super::*;

    #[test]
    fn mock_http_server_serves_reply_and_shuts_down_cleanly_with_unconsumed_replies() {
        let server = MockHttpServer::from((
            "/health",
            vec![
                MockHttpReply::from((200, "ok", [("X-Test", "1")].as_slice())).0,
                MockHttpReply::from((200, "unused", [].as_slice())).0,
            ],
        ));
        let addr = server.base_url.strip_prefix("http://").unwrap();
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 200 fixture\r\n"));
        assert!(response.ends_with("\r\n\r\nok"));
        let received =
            ReceivedMockHttpRequest::try_from((&server.requests, Duration::from_secs(1)))
                .unwrap()
                .0;
        assert!(received.starts_with("GET /health HTTP/1.1\r\n"));
    }
}
