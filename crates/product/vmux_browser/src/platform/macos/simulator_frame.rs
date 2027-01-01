use std::str;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bevy_ecs::prelude::Component;
use bevy_log::error;
use vmux_job::worker::{WorkerPool, WorkerTask};
use vmux_page::{AssetReply, AssetResponse};

use super::LoopbackHttpRequest;

const SIMULATOR_FRAME_WORKER_COUNT: usize = 2;
const SIMULATOR_FRAME_QUEUE_CAPACITY: usize = 16;

#[derive(Component, Clone)]
pub(super) struct SimulatorFramePool(pub(super) Arc<WorkerPool>);

impl Default for SimulatorFramePool {
    fn default() -> Self {
        Self(Arc::new(WorkerPool::from((
            "vmux-sim-frame",
            SIMULATOR_FRAME_WORKER_COUNT,
            SIMULATOR_FRAME_QUEUE_CAPACITY,
        ))))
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
    task: Mutex<Option<WorkerTask<()>>>,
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

pub(super) struct SimulatorReplyGuard {
    id: u64,
    current: Arc<AtomicU64>,
    reply: Option<AssetReply>,
}

impl Drop for SimulatorReplyGuard {
    fn drop(&mut self) {
        if let Some(reply) = self.reply.take() {
            let reason = if self.current.load(Ordering::Acquire) == self.id {
                "simulator frame queue full"
            } else {
                "simulator frame request was superseded"
            };
            let _ = AssetResponse::from((reply, reason));
        }
    }
}

pub(super) struct SimulatorFrame {
    pub(super) generation: u64,
    pub(super) bytes: Vec<u8>,
}

impl From<SimulatorFramePool> for SimulatorFrameProxy {
    fn from(pool: SimulatorFramePool) -> Self {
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
}

impl From<(&SimulatorFrameProxy, SimulatorFrameRequest, AssetReply)> for SimulatorReplyGuard {
    fn from(
        (proxy, request, reply): (&SimulatorFrameProxy, SimulatorFrameRequest, AssetReply),
    ) -> Self {
        let previous = proxy
            .current_job
            .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                Some(current.wrapping_add(1).max(1))
            })
            .unwrap_or_default();
        let id = previous.wrapping_add(1).max(1);
        let mut guard = Self {
            id,
            current: proxy.current_job.clone(),
            reply: Some(reply),
        };
        if let Ok(task) = WorkerTask::try_from((&*proxy.pool.0, None, move || {
            let Some(reply) = guard.reply.take() else {
                return;
            };
            if guard.current.load(Ordering::Acquire) != guard.id {
                let _ = AssetResponse::from((reply, "simulator frame request was superseded"));
                return;
            }
            match SimulatorFrame::try_from((&request, SimulatorFrameRequest::MAX_RESPONSE_BYTES)) {
                Ok(frame) => {
                    if guard.current.load(Ordering::Acquire) != guard.id {
                        let _ =
                            AssetResponse::from((reply, "simulator frame request was superseded"));
                        return;
                    }
                    let mut body = Vec::with_capacity(8 + frame.bytes.len());
                    body.extend_from_slice(&frame.generation.to_le_bytes());
                    body.extend_from_slice(&frame.bytes);
                    let _ = AssetResponse::from((reply, 200, "application/octet-stream", body));
                }
                Err(error) => {
                    error!("simulator frame proxy request failed: {error}");
                    let _ = AssetResponse::from((reply, error.as_str()));
                }
            }
        })) {
            let previous_task = proxy
                .active
                .task
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .replace(task);
            drop(previous_task);
        }
        Self {
            id,
            current: proxy.current_job.clone(),
            reply: None,
        }
    }
}

impl SimulatorFrameRequest {
    const PATH: &'static str = "/__simulator-frame";
    const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
    const READ_TIMEOUT: Duration = Duration::from_secs(5);
    const WRITE_TIMEOUT: Duration = Duration::from_secs(2);
    const MAX_RESPONSE_BYTES: u64 = 32 * 1024 * 1024;
}

impl TryFrom<(&str, &str)> for SimulatorFrameRequest {
    type Error = Option<&'static str>;

    fn try_from((request_url, page_url): (&str, &str)) -> Result<Self, Self::Error> {
        let parsed =
            url::Url::parse(request_url).map_err(|_| Some("simulator frame URL is invalid"))?;
        if parsed.path() != Self::PATH {
            return Err(None);
        }
        if parsed.scheme() != "vmux" {
            return Err(Some("simulator frame URL is unavailable"));
        }
        let page = url::Url::parse(page_url).map_err(|_| Some("simulator page URL is invalid"))?;
        if page.scheme() != "vmux" || page.host_str() != Some("simulator") {
            return Err(Some("simulator frames are unavailable to this page"));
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
            return Err(Some("simulator frame port is invalid"));
        };
        if port == 0 {
            return Err(Some("simulator frame port is invalid"));
        }
        let Some(capability) = capability else {
            return Err(Some("simulator frame capability is missing"));
        };
        if capability.len() != 32 || !capability.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(Some("simulator frame capability is invalid"));
        }
        Ok(Self {
            port,
            capability,
            after: after.unwrap_or(0),
        })
    }
}

impl TryFrom<(&SimulatorFrameRequest, u64)> for SimulatorFrame {
    type Error = String;

    fn try_from((source, max_bytes): (&SimulatorFrameRequest, u64)) -> Result<Self, Self::Error> {
        let request = format!(
            "GET /{capability}?after={after} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n",
            capability = source.capability,
            after = source.after,
            port = source.port,
        );
        let response = Vec::try_from(LoopbackHttpRequest {
            port: source.port,
            request,
            connect_timeout: SimulatorFrameRequest::CONNECT_TIMEOUT,
            read_timeout: SimulatorFrameRequest::READ_TIMEOUT,
            write_timeout: SimulatorFrameRequest::WRITE_TIMEOUT,
            max_bytes,
        })?;
        Self::try_from((response, source.after))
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
        let err = SimulatorFrame::try_from((&request, 512))
            .err()
            .expect("expected cap error");
        assert!(err.contains("size limit"));
        let _ = server.join();
    }
}
