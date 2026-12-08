use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use bevy_tasks::{IoTaskPool, Task, TaskPool, block_on};

#[derive(Clone, Default)]
pub struct MockHttpRequests {
    shared: Arc<(Mutex<VecDeque<String>>, Condvar)>,
}

impl MockHttpRequests {
    fn push(&self, request: String) {
        let (lock, ready) = &*self.shared;
        lock.lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push_back(request);
        ready.notify_one();
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<String, &'static str> {
        let deadline = Instant::now() + timeout;
        let (lock, ready) = &*self.shared;
        let mut queue = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        loop {
            if let Some(request) = queue.pop_front() {
                return Ok(request);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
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
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock HTTP listener");
        let addr = listener.local_addr().expect("mock HTTP local addr");
        let base_url = format!("http://{addr}");
        let url = if path.starts_with('/') {
            format!("{base_url}{path}")
        } else if path.is_empty() {
            base_url.clone()
        } else {
            format!("{base_url}/{path}")
        };
        listener
            .set_nonblocking(true)
            .expect("configure non-blocking mock HTTP listener");
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&stopped);
        let requests = MockHttpRequests::default();
        let send = requests.clone();
        let worker = IoTaskPool::get_or_init(TaskPool::new).spawn(async move {
            for reply in replies {
                let mut stream = loop {
                    if stop.load(Ordering::Acquire) {
                        return;
                    }
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(1));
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
                let request = Self::read_request(&mut stream);
                send.push(request);
                let _ = stream.write_all(reply.as_bytes());
            }
        });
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

    fn read_request(stream: &mut TcpStream) -> String {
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
            return header_text;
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
        full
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
