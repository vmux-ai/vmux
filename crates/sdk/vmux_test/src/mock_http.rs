use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use bevy_tasks::{Task, block_on};
use vmux_time::Clock;

use crate::platform::{MockHttpHost, MockHttpPlatform};

#[derive(Clone, Default)]
pub struct MockHttpRequests {
    shared: Arc<(Mutex<VecDeque<String>>, Condvar)>,
}

impl MockHttpRequests {
    pub(crate) fn push(&self, request: String) {
        let (lock, ready) = &*self.shared;
        lock.lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push_back(request);
        ready.notify_one();
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<String, &'static str> {
        let clock = Clock::real();
        let deadline = clock.deadline(timeout);
        let (lock, ready) = &*self.shared;
        let mut queue = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        loop {
            if let Some(request) = queue.pop_front() {
                return Ok(request);
            }
            let remaining = deadline.saturating_duration_since(clock.now());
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

pub struct MockHttpServer {
    base_url: String,
    url: String,
    requests: MockHttpRequests,
    stopped: Arc<AtomicBool>,
    worker: Option<Task<()>>,
}

impl MockHttpServer {
    pub fn new(path: &str, replies: Vec<String>) -> Self {
        let (listener, addr) = MockHttpHost::bind_loopback();
        let base_url = format!("http://{addr}");
        let url = if path.starts_with('/') {
            format!("{base_url}{path}")
        } else if path.is_empty() {
            base_url.clone()
        } else {
            format!("{base_url}/{path}")
        };
        let stopped = Arc::new(AtomicBool::new(false));
        let requests = MockHttpRequests::default();
        let worker =
            MockHttpHost::spawn_worker(listener, replies, Arc::clone(&stopped), requests.clone());
        Self {
            base_url,
            url,
            requests,
            stopped,
            worker: Some(worker),
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn requests(&self) -> &MockHttpRequests {
        &self.requests
    }

    pub fn reply(status: u16, body: &str, headers: &[(&str, &str)]) -> String {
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
        response
    }
}

impl Drop for MockHttpServer {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            block_on(worker);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpStream;

    use super::*;

    #[test]
    fn mock_http_server_serves_reply_and_shuts_down_cleanly_with_unconsumed_replies() {
        let server = MockHttpServer::new(
            "/health",
            vec![
                MockHttpServer::reply(200, "ok", &[("X-Test", "1")]),
                MockHttpServer::reply(200, "unused", &[]),
            ],
        );
        let addr = server.base_url().strip_prefix("http://").unwrap();
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 200 fixture\r\n"));
        assert!(response.ends_with("\r\n\r\nok"));
        let received = server
            .requests()
            .recv_timeout(Duration::from_secs(1))
            .unwrap();
        assert!(received.starts_with("GET /health HTTP/1.1\r\n"));
    }
}
