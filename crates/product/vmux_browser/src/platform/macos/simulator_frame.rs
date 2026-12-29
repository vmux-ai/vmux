use std::str;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bevy_ecs::prelude::Component;
use bevy_log::error;
use vmux_job::blocking::{BlockingPool, BlockingTask};
use vmux_page::AssetReply;

use super::LoopbackHttpRequest;

const SIMULATOR_FRAME_WORKER_COUNT: usize = 2;
const SIMULATOR_FRAME_QUEUE_CAPACITY: usize = 16;

#[derive(Component, Clone)]
pub(super) struct SimulatorFramePool(pub(super) Arc<BlockingPool>);

impl Default for SimulatorFramePool {
    fn default() -> Self {
        Self(Arc::new(BlockingPool::new(
            "vmux-sim-frame",
            SIMULATOR_FRAME_WORKER_COUNT,
            SIMULATOR_FRAME_QUEUE_CAPACITY,
        )))
    }
}

pub(super) struct SimulatorFrameRequest {
    pub(super) port: u16,
    pub(super) capability: String,
    pub(super) after: u64,
}

pub(super) struct SimulatorFrameProxy {
    current_job: Arc<AtomicU64>,
    active: ActiveSimulatorTask,
    pool: SimulatorFramePool,
}

struct ActiveSimulatorTask {
    current: Arc<AtomicU64>,
    task: Mutex<Option<BlockingTask<()>>>,
}

impl Drop for ActiveSimulatorTask {
    fn drop(&mut self) {
        let _ = self
            .current
            .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                Some(current.wrapping_add(1).max(1))
            });
        let active = self.task.lock().unwrap_or_else(|e| e.into_inner()).take();
        drop(active);
    }
}

struct SimulatorReplyGuard {
    id: u64,
    current: Arc<AtomicU64>,
    reply: Arc<Mutex<Option<AssetReply>>>,
}

impl Drop for SimulatorReplyGuard {
    fn drop(&mut self) {
        if let Some(reply) = self.reply.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let reason = if self.current.load(Ordering::Acquire) == self.id {
                "simulator frame queue full"
            } else {
                "simulator frame request was superseded"
            };
            reply.fail(reason);
        }
    }
}

struct SimulatorFrameJob {
    request: SimulatorFrameRequest,
    guard: SimulatorReplyGuard,
}

pub(super) struct SimulatorFrame {
    pub(super) generation: u64,
    pub(super) bytes: Vec<u8>,
}

impl SimulatorFrameProxy {
    pub(super) fn new(pool: SimulatorFramePool) -> Self {
        let current_job = Arc::new(AtomicU64::new(0));
        Self {
            active: ActiveSimulatorTask {
                current: Arc::clone(&current_job),
                task: Mutex::new(None),
            },
            current_job,
            pool,
        }
    }

    pub(super) fn fetch(&self, request: SimulatorFrameRequest, reply: AssetReply) {
        let previous = self
            .current_job
            .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                Some(current.wrapping_add(1).max(1))
            })
            .unwrap_or_default();
        let id = previous.wrapping_add(1).max(1);
        let slot = Arc::new(Mutex::new(Some(reply)));
        let job = SimulatorFrameJob {
            request,
            guard: SimulatorReplyGuard {
                id,
                current: self.current_job.clone(),
                reply: Arc::clone(&slot),
            },
        };
        if let Some(task) = self.pool.0.spawn(None, move || {
            job.run();
        }) {
            let previous_task = self
                .active
                .task
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .replace(task);
            drop(previous_task);
        } else if let Some(reply) = slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
            reply.fail("simulator frame queue full");
        }
    }
}

impl SimulatorFrameJob {
    fn run(self) {
        let Some(reply) = self
            .guard
            .reply
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        else {
            return;
        };
        if !self.is_current() {
            reply.fail("simulator frame request was superseded");
            return;
        }
        match self.request.fetch() {
            Ok(frame) => {
                if !self.is_current() {
                    reply.fail("simulator frame request was superseded");
                    return;
                }
                let mut body = Vec::with_capacity(8 + frame.bytes.len());
                body.extend_from_slice(&frame.generation.to_le_bytes());
                body.extend_from_slice(&frame.bytes);
                reply.respond(200, "application/octet-stream", body);
            }
            Err(error) => {
                error!("simulator frame proxy request failed: {error}");
                reply.fail(&error);
            }
        }
    }

    fn is_current(&self) -> bool {
        self.guard.current.load(Ordering::Acquire) == self.guard.id
    }
}

impl SimulatorFrameRequest {
    const PATH: &'static str = "/__simulator-frame";
    const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
    const READ_TIMEOUT: Duration = Duration::from_secs(5);
    const WRITE_TIMEOUT: Duration = Duration::from_secs(2);
    const MAX_RESPONSE_BYTES: u64 = 32 * 1024 * 1024;

    pub(super) fn parse(request_url: &str, page_url: &str) -> Result<Option<Self>, &'static str> {
        let parsed = url::Url::parse(request_url).map_err(|_| "simulator frame URL is invalid")?;
        if parsed.path() != Self::PATH {
            return Ok(None);
        }
        if parsed.scheme() != "vmux" {
            return Err("simulator frame URL is unavailable");
        }
        let page = url::Url::parse(page_url).map_err(|_| "simulator page URL is invalid")?;
        if page.scheme() != "vmux" || page.host_str() != Some("simulator") {
            return Err("simulator frames are unavailable to this page");
        }
        let mut port = None;
        let mut capability = None;
        let mut after = None;
        for (name, value) in parsed.query_pairs() {
            match name.as_ref() {
                "port" => port = value.parse().ok(),
                "capability" => capability = Some(value.into_owned()),
                "after" => after = value.parse().ok(),
                _ => {}
            }
        }
        let Some(port) = port else {
            return Err("simulator frame port is invalid");
        };
        if port == 0 {
            return Err("simulator frame port is invalid");
        }
        let Some(capability) = capability else {
            return Err("simulator frame capability is missing");
        };
        if capability.len() != 32 || !capability.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("simulator frame capability is invalid");
        }
        Ok(Some(Self {
            port,
            capability,
            after: after.unwrap_or(0),
        }))
    }

    fn fetch(&self) -> Result<SimulatorFrame, String> {
        self.fetch_with_cap(Self::MAX_RESPONSE_BYTES)
    }

    fn fetch_with_cap(&self, max_bytes: u64) -> Result<SimulatorFrame, String> {
        let request = format!(
            "GET /{capability}?after={after} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n",
            capability = self.capability,
            after = self.after,
            port = self.port,
        );
        let response = Vec::try_from(LoopbackHttpRequest {
            port: self.port,
            request,
            connect_timeout: Self::CONNECT_TIMEOUT,
            read_timeout: Self::READ_TIMEOUT,
            write_timeout: Self::WRITE_TIMEOUT,
            max_bytes,
        })?;
        SimulatorFrame::try_from((response, self.after))
    }
}

impl TryFrom<(Vec<u8>, u64)> for SimulatorFrame {
    type Error = String;

    fn try_from((response, after): (Vec<u8>, u64)) -> Result<Self, Self::Error> {
        let header_end = response
            .windows(4)
            .position(|bytes| bytes == b"\r\n\r\n")
            .map(|index| index + 4)
            .ok_or_else(|| "simulator frame response has no headers".to_string())?;
        let headers = str::from_utf8(&response[..header_end])
            .map_err(|_| "simulator frame response headers are invalid".to_string())?;
        let mut lines = headers.lines();
        let status = lines
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|status| status.parse::<u16>().ok())
            .ok_or_else(|| "simulator frame response status is invalid".to_string())?;
        if status != 200 {
            return Err(format!("simulator frame returned {status}"));
        }
        let mut generation = None;
        let mut content_length = None;
        for line in lines {
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            if name.eq_ignore_ascii_case("x-vmux-generation") {
                generation = value.trim().parse::<u64>().ok();
            }
            if name.eq_ignore_ascii_case("content-length") {
                content_length = value.trim().parse::<usize>().ok();
            }
        }
        let bytes = response[header_end..].to_vec();
        if content_length != Some(bytes.len()) {
            return Err("simulator frame response length is invalid".to_string());
        }
        Ok(Self {
            generation: generation.unwrap_or(after.wrapping_add(1)),
            bytes,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, SocketAddrV4, TcpListener};
    use std::thread;

    use super::*;

    #[test]
    fn fetch_with_cap_rejects_oversized_response_stream() {
        let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut req = [0u8; 256];
                let _ = stream.read(&mut req);
                let _ = stream.write_all(&vec![b'a'; 2048]);
            }
        });
        let request = SimulatorFrameRequest {
            port,
            capability: "0123456789abcdef0123456789abcdef".to_string(),
            after: 0,
        };
        let err = request
            .fetch_with_cap(512)
            .err()
            .expect("expected cap error");
        assert!(err.contains("size limit"));
        let _ = server.join();
    }
}
