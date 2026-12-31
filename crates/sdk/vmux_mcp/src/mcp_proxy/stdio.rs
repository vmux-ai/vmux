use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use serde_json::Value;
use tokio::runtime::Handle;
use url::Url;
use vmux_http::StatusCode;
use vmux_http::client::AsyncHttpClient;

use crate::mcp_config::{AuthSpec, ServerSpec};
use crate::proxy::{
    BoundedLineCount, JsonRpcIo, JsonRpcWritten, MAX_EVENT_BYTES, OpenedSseStream,
    SseEndpointFrame, SseFramePump, SsePumpTask, SseStreamClient,
};

use super::relay::{
    BuiltProxyHeaders, HeaderBuildRequest, HttpRelay, HttpRelayPost, RelayResponseFrames,
};

pub(super) struct RemoteStdioLoop<'a> {
    pub(super) relay: &'a HttpRelay,
    pub(super) spec: &'a ServerSpec,
    pub(super) runtime: &'a Handle,
}

impl TryFrom<RemoteStdioLoop<'_>> for () {
    type Error = String;

    fn try_from(loop_cfg: RemoteStdioLoop<'_>) -> Result<Self, Self::Error> {
        match loop_cfg.spec {
            ServerSpec::Http {
                url,
                headers,
                header_env,
                bearer_token_env_var,
                auth,
                ..
            } => {
                let (stdin, stdout) = (io::stdin(), io::stdout());
                let (mut reader, mut writer) = (stdin.lock(), stdout.lock());
                let http_loop = HttpStdioLoop {
                    relay: loop_cfg.relay,
                    url,
                    headers,
                    header_env,
                    bearer_env: bearer_token_env_var.as_deref(),
                    auth,
                };
                HttpStdioDone::try_from((
                    &http_loop,
                    &mut reader as &mut dyn BufRead,
                    &mut writer as &mut dyn Write,
                ))
                .map(|_| ())
            }
            ServerSpec::Sse {
                url,
                headers,
                header_env,
                bearer_token_env_var,
                auth,
                ..
            } => {
                let stdin = io::stdin();
                let mut reader = stdin.lock();
                let sse_loop = SseStdioLoop {
                    relay: loop_cfg.relay,
                    url,
                    headers,
                    header_env,
                    bearer_env: bearer_token_env_var.as_deref(),
                    auth,
                    runtime: loop_cfg.runtime,
                };
                SseStdioDone::try_from((
                    &sse_loop,
                    &mut reader as &mut dyn BufRead,
                    Arc::new(Mutex::new(io::stdout())),
                ))
                .map(|_| ())
            }
            ServerSpec::Stdio { .. } => unreachable!(),
        }
    }
}

pub(super) struct HttpStdioLoop<'a> {
    pub(super) relay: &'a HttpRelay,
    pub(super) url: &'a str,
    pub(super) headers: &'a BTreeMap<String, String>,
    pub(super) header_env: &'a BTreeMap<String, String>,
    pub(super) bearer_env: Option<&'a str>,
    pub(super) auth: &'a AuthSpec,
}

pub(super) struct HttpStdioDone;

impl TryFrom<(&HttpStdioLoop<'_>, &mut dyn BufRead, &mut dyn Write)> for HttpStdioDone {
    type Error = String;

    fn try_from(
        (loop_cfg, reader, writer): (&HttpStdioLoop<'_>, &mut dyn BufRead, &mut dyn Write),
    ) -> Result<Self, Self::Error> {
        let io = JsonRpcIo {
            max_bytes: MAX_EVENT_BYTES,
        };
        let mut line = String::new();
        loop {
            let count = BoundedLineCount::try_from((&io, &mut *reader, &mut line))?.0;
            if count == 0 {
                return Ok(Self);
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let message: Value = match serde_json::from_str(trimmed) {
                Ok(value) => value,
                Err(error) => {
                    JsonRpcWritten::try_from((
                        &io,
                        &mut *writer,
                        None,
                        format!("invalid JSON-RPC input: {error}"),
                    ))?;
                    continue;
                }
            };
            let request_id = message.get("id").cloned();
            match RelayResponseFrames::try_from(HttpRelayPost {
                relay: loop_cfg.relay,
                post_url: loop_cfg.url,
                resource_url: loop_cfg.url,
                headers: loop_cfg.headers,
                header_env: loop_cfg.header_env,
                bearer_env: loop_cfg.bearer_env,
                auth: loop_cfg.auth,
                body: trimmed,
            }) {
                Ok(RelayResponseFrames(frames)) => {
                    for frame in frames {
                        JsonRpcWritten::try_from((&io, &mut *writer, &frame))?;
                    }
                }
                Err(error) => {
                    if let Some(id) = request_id {
                        JsonRpcWritten::try_from((&io, &mut *writer, Some(id), error))?;
                    }
                }
            }
        }
    }
}

pub(super) struct SseStdioLoop<'a> {
    pub(super) relay: &'a HttpRelay,
    pub(super) url: &'a str,
    pub(super) headers: &'a BTreeMap<String, String>,
    pub(super) header_env: &'a BTreeMap<String, String>,
    pub(super) bearer_env: Option<&'a str>,
    pub(super) auth: &'a AuthSpec,
    pub(super) runtime: &'a Handle,
}

#[derive(Debug)]
pub(super) struct SseStdioDone;

impl<W: Write + Send + 'static> TryFrom<(&SseStdioLoop<'_>, &mut dyn BufRead, Arc<Mutex<W>>)>
    for SseStdioDone
{
    type Error = String;

    fn try_from(
        (loop_cfg, reader, writer): (&SseStdioLoop<'_>, &mut dyn BufRead, Arc<Mutex<W>>),
    ) -> Result<Self, Self::Error> {
        let is_oauth = matches!(loop_cfg.auth, AuthSpec::OAuth { .. });
        let client = AsyncHttpClient::try_from(Duration::from_secs(15))
            .map_err(|error| error.to_string())?;
        let sse = SseStreamClient {
            timeout: Duration::from_secs(60),
        };
        let open = |refresh| {
            let built = BuiltProxyHeaders::try_from(&HeaderBuildRequest {
                builder: &loop_cfg.relay.headers,
                url: loop_cfg.url,
                headers: loop_cfg.headers,
                header_env: loop_cfg.header_env,
                bearer_env: loop_cfg.bearer_env,
                is_oauth,
                force_refresh: refresh,
            })?
            .0;
            OpenedSseStream::try_from((
                &sse,
                loop_cfg.runtime,
                &client,
                loop_cfg.url,
                built.as_slice(),
            ))
            .map(|opened| opened.0)
        };
        let mut response = open(false)?;
        if response.status == StatusCode::UNAUTHORIZED && is_oauth {
            response = open(true)?;
        }
        if !response.status.is_success() {
            return Err(format!("MCP SSE stream failed ({})", response.status));
        }
        let base_url = Url::parse(loop_cfg.url).map_err(|error| error.to_string())?;
        let SseEndpointFrame(endpoint, leftover) =
            SseEndpointFrame::try_from((&sse, loop_cfg.runtime, &mut response, &base_url))?;
        if endpoint.origin() != base_url.origin() {
            return Err("MCP SSE endpoint origin does not match server URL".to_string());
        }
        let (sender, receiver) = mpsc::sync_channel::<Value>(64);
        let pump = SseFramePump {
            max_bytes: MAX_EVENT_BYTES,
        };
        let sse_task = SsePumpTask::from((pump, loop_cfg.runtime, response, leftover, sender)).0;
        let sink = Arc::clone(&writer);
        let writer_task = loop_cfg.runtime.spawn_blocking(move || {
            let io = JsonRpcIo {
                max_bytes: MAX_EVENT_BYTES,
            };
            while let Ok(frame) = receiver.recv() {
                let mut out = sink.lock().unwrap_or_else(|error| error.into_inner());
                if JsonRpcWritten::try_from((&io, &mut *out, &frame)).is_err() {
                    break;
                }
            }
        });
        let result = SseStdinDrained::try_from((
            SseStdinPump {
                relay: loop_cfg.relay,
                endpoint: endpoint.as_str(),
                url: loop_cfg.url,
                headers: loop_cfg.headers,
                header_env: loop_cfg.header_env,
                bearer_env: loop_cfg.bearer_env,
                auth: loop_cfg.auth,
                writer: &*writer,
            },
            reader,
        ))
        .map(|_| Self);
        sse_task.abort();
        drop(writer_task);
        result
    }
}

struct SseStdinPump<'a, W> {
    relay: &'a HttpRelay,
    endpoint: &'a str,
    url: &'a str,
    headers: &'a BTreeMap<String, String>,
    header_env: &'a BTreeMap<String, String>,
    bearer_env: Option<&'a str>,
    auth: &'a AuthSpec,
    writer: &'a Mutex<W>,
}

struct SseStdinDrained;

impl<W: Write> TryFrom<(SseStdinPump<'_, W>, &mut dyn BufRead)> for SseStdinDrained {
    type Error = String;

    fn try_from(
        (pump, reader): (SseStdinPump<'_, W>, &mut dyn BufRead),
    ) -> Result<Self, Self::Error> {
        let io = JsonRpcIo {
            max_bytes: MAX_EVENT_BYTES,
        };
        let mut line = String::new();
        loop {
            let count = BoundedLineCount::try_from((&io, &mut *reader, &mut line))?.0;
            if count == 0 {
                break;
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let message: Value = match serde_json::from_str(trimmed) {
                Ok(value) => value,
                Err(error) => {
                    let mut out = pump
                        .writer
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    JsonRpcWritten::try_from((
                        &io,
                        &mut *out,
                        None,
                        format!("invalid JSON-RPC input: {error}"),
                    ))?;
                    continue;
                }
            };
            let request_id = message.get("id").cloned();
            match RelayResponseFrames::try_from(HttpRelayPost {
                relay: pump.relay,
                post_url: pump.endpoint,
                resource_url: pump.url,
                headers: pump.headers,
                header_env: pump.header_env,
                bearer_env: pump.bearer_env,
                auth: pump.auth,
                body: trimmed,
            }) {
                Ok(RelayResponseFrames(frames)) => {
                    if !frames.is_empty() {
                        let mut out = pump
                            .writer
                            .lock()
                            .unwrap_or_else(|error| error.into_inner());
                        for frame in frames {
                            JsonRpcWritten::try_from((&io, &mut *out, &frame))?;
                        }
                    }
                }
                Err(error) => {
                    if let Some(id) = request_id {
                        let mut out = pump
                            .writer
                            .lock()
                            .unwrap_or_else(|error| error.into_inner());
                        JsonRpcWritten::try_from((&io, &mut *out, Some(id), error))?;
                    }
                }
            }
        }
        Ok(Self)
    }
}
