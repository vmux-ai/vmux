use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};
use std::sync::{Arc, Mutex};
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
    relay: &'a HttpRelay,
    spec: &'a ServerSpec,
    runtime: &'a Handle,
}

impl<'a> RemoteStdioLoop<'a> {
    pub(super) fn new(relay: &'a HttpRelay, spec: &'a ServerSpec, runtime: &'a Handle) -> Self {
        Self {
            relay,
            spec,
            runtime,
        }
    }

    pub(super) fn run(&self) -> Result<(), String> {
        match self.spec {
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
                HttpStdioLoop::new(
                    self.relay,
                    url,
                    headers,
                    header_env,
                    bearer_token_env_var.as_deref(),
                    auth,
                )
                .run(&mut reader, &mut writer)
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
                SseStdioLoop::new(
                    self.relay,
                    url,
                    headers,
                    header_env,
                    bearer_token_env_var.as_deref(),
                    auth,
                    self.runtime,
                )
                .run(&mut reader, Arc::new(Mutex::new(io::stdout())))
            }
            ServerSpec::Stdio { .. } => unreachable!(),
        }
    }
}

pub(super) struct HttpStdioLoop<'a> {
    relay: &'a HttpRelay,
    url: &'a str,
    headers: &'a BTreeMap<String, String>,
    header_env: &'a BTreeMap<String, String>,
    bearer_env: Option<&'a str>,
    auth: &'a AuthSpec,
}

impl<'a> HttpStdioLoop<'a> {
    pub(super) fn new(
        relay: &'a HttpRelay,
        url: &'a str,
        headers: &'a BTreeMap<String, String>,
        header_env: &'a BTreeMap<String, String>,
        bearer_env: Option<&'a str>,
        auth: &'a AuthSpec,
    ) -> Self {
        Self {
            relay,
            url,
            headers,
            header_env,
            bearer_env,
            auth,
        }
    }

    pub(super) fn run(
        &self,
        reader: &mut dyn BufRead,
        writer: &mut dyn Write,
    ) -> Result<(), String> {
        let io = JsonRpcIo {
            max_bytes: MAX_EVENT_BYTES,
        };
        let mut line = String::new();
        loop {
            let count = BoundedLineCount::try_from((&io, &mut *reader, &mut line))?.0;
            if count == 0 {
                return Ok(());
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
                relay: self.relay,
                post_url: self.url,
                resource_url: self.url,
                headers: self.headers,
                header_env: self.header_env,
                bearer_env: self.bearer_env,
                auth: self.auth,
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
    relay: &'a HttpRelay,
    url: &'a str,
    headers: &'a BTreeMap<String, String>,
    header_env: &'a BTreeMap<String, String>,
    bearer_env: Option<&'a str>,
    auth: &'a AuthSpec,
    runtime: &'a Handle,
}

impl<'a> SseStdioLoop<'a> {
    pub(super) fn new(
        relay: &'a HttpRelay,
        url: &'a str,
        headers: &'a BTreeMap<String, String>,
        header_env: &'a BTreeMap<String, String>,
        bearer_env: Option<&'a str>,
        auth: &'a AuthSpec,
        runtime: &'a Handle,
    ) -> Self {
        Self {
            relay,
            url,
            headers,
            header_env,
            bearer_env,
            auth,
            runtime,
        }
    }

    pub(super) fn run<W: Write + Send + 'static>(
        &self,
        reader: &mut dyn BufRead,
        writer: Arc<Mutex<W>>,
    ) -> Result<(), String> {
        let is_oauth = matches!(self.auth, AuthSpec::OAuth { .. });
        let client =
            AsyncHttpClient::new(Duration::from_secs(15)).map_err(|error| error.to_string())?;
        let sse = SseStreamClient {
            timeout: Duration::from_secs(60),
        };
        let open = |refresh| {
            let built = BuiltProxyHeaders::try_from(&HeaderBuildRequest {
                builder: &self.relay.headers,
                url: self.url,
                headers: self.headers,
                header_env: self.header_env,
                bearer_env: self.bearer_env,
                is_oauth,
                force_refresh: refresh,
            })?
            .0;
            OpenedSseStream::try_from((&sse, self.runtime, &client, self.url, built.as_slice()))
                .map(|opened| opened.0)
        };
        let mut response = open(false)?;
        if response.status() == StatusCode::UNAUTHORIZED && is_oauth {
            response = open(true)?;
        }
        if !response.status().is_success() {
            return Err(format!("MCP SSE stream failed ({})", response.status()));
        }
        let base_url = Url::parse(self.url).map_err(|error| error.to_string())?;
        let SseEndpointFrame(endpoint, leftover) =
            SseEndpointFrame::try_from((&sse, self.runtime, &mut response, &base_url))?;
        if endpoint.origin() != base_url.origin() {
            return Err("MCP SSE endpoint origin does not match server URL".to_string());
        }
        let (sender, receiver) = crossbeam_channel::bounded::<Value>(64);
        let pump = SseFramePump {
            max_bytes: MAX_EVENT_BYTES,
        };
        let sse_task = SsePumpTask::from((pump, self.runtime, response, leftover, sender)).0;
        let sink = Arc::clone(&writer);
        let writer_task = self.runtime.spawn_blocking(move || {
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
                relay: self.relay,
                endpoint: endpoint.as_str(),
                url: self.url,
                headers: self.headers,
                header_env: self.header_env,
                bearer_env: self.bearer_env,
                auth: self.auth,
                writer: &writer,
            },
            reader,
        ))
        .map(|_| ());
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
    writer: &'a Arc<Mutex<W>>,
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
