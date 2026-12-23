use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use url::Url;
use vmux_http::StatusCode;
use vmux_http::client::AsyncHttpClient;

use crate::mcp_config::{McpAuthSpec, McpServerSpec};
use crate::proxy::{JsonRpcIo, MAX_EVENT_BYTES, SseFramePump, SseStreamClient};

use super::relay::HttpRelay;

pub(super) struct RemoteStdioLoop<'a> {
    relay: &'a HttpRelay,
    spec: &'a McpServerSpec,
    runtime: &'a tokio::runtime::Handle,
}

impl<'a> RemoteStdioLoop<'a> {
    pub(super) fn new(
        relay: &'a HttpRelay,
        spec: &'a McpServerSpec,
        runtime: &'a tokio::runtime::Handle,
    ) -> Self {
        Self {
            relay,
            spec,
            runtime,
        }
    }

    pub(super) fn run(&self) -> Result<(), String> {
        match self.spec {
            McpServerSpec::Http {
                url,
                headers,
                header_env,
                bearer_token_env_var,
                auth,
                ..
            } => {
                let (stdin, stdout) = (std::io::stdin(), std::io::stdout());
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
            McpServerSpec::Sse {
                url,
                headers,
                header_env,
                bearer_token_env_var,
                auth,
                ..
            } => {
                let stdin = std::io::stdin();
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
                .run(&mut reader, Arc::new(Mutex::new(std::io::stdout())))
            }
            McpServerSpec::Stdio { .. } => unreachable!(),
        }
    }
}

pub(super) struct HttpStdioLoop<'a> {
    relay: &'a HttpRelay,
    url: &'a str,
    headers: &'a BTreeMap<String, String>,
    header_env: &'a BTreeMap<String, String>,
    bearer_env: Option<&'a str>,
    auth: &'a McpAuthSpec,
}

impl<'a> HttpStdioLoop<'a> {
    pub(super) fn new(
        relay: &'a HttpRelay,
        url: &'a str,
        headers: &'a BTreeMap<String, String>,
        header_env: &'a BTreeMap<String, String>,
        bearer_env: Option<&'a str>,
        auth: &'a McpAuthSpec,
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
            let count = io.read_bounded_line(reader, &mut line)?;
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
                    io.write_error(writer, None, format!("invalid JSON-RPC input: {error}"))?;
                    continue;
                }
            };
            let request_id = message.get("id").cloned();
            match self.relay.post_http(
                self.url,
                self.url,
                self.headers,
                self.header_env,
                self.bearer_env,
                self.auth,
                trimmed,
            ) {
                Ok(frames) => {
                    for frame in frames {
                        io.write_frame(writer, &frame)?;
                    }
                }
                Err(error) => {
                    if let Some(id) = request_id {
                        io.write_error(writer, Some(id), error)?;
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
    auth: &'a McpAuthSpec,
    runtime: &'a tokio::runtime::Handle,
}

impl<'a> SseStdioLoop<'a> {
    pub(super) fn new(
        relay: &'a HttpRelay,
        url: &'a str,
        headers: &'a BTreeMap<String, String>,
        header_env: &'a BTreeMap<String, String>,
        bearer_env: Option<&'a str>,
        auth: &'a McpAuthSpec,
        runtime: &'a tokio::runtime::Handle,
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
        let is_oauth = matches!(self.auth, McpAuthSpec::OAuth { .. });
        let stream_client =
            AsyncHttpClient::new(Duration::from_secs(15)).map_err(|error| error.to_string())?;
        let sse = SseStreamClient {
            timeout: Duration::from_secs(60),
        };
        let built = self.relay.headers.build(
            self.url,
            self.headers,
            self.header_env,
            self.bearer_env,
            is_oauth,
            false,
        )?;
        let mut response = sse.open(self.runtime, &stream_client, self.url, &built)?;
        if response.status() == StatusCode::UNAUTHORIZED && is_oauth {
            let refreshed = self.relay.headers.build(
                self.url,
                self.headers,
                self.header_env,
                self.bearer_env,
                true,
                true,
            )?;
            response = sse.open(self.runtime, &stream_client, self.url, &refreshed)?;
        }
        if !response.status().is_success() {
            return Err(format!("MCP SSE stream failed ({})", response.status()));
        }
        let base_url = Url::parse(self.url).map_err(|error| error.to_string())?;
        let (endpoint, leftover) = sse.block_on(self.runtime, async {
            tokio::time::timeout(
                Duration::from_secs(60),
                sse.read_endpoint(&mut response, &base_url),
            )
            .await
            .map_err(|_| "timed out waiting for MCP SSE endpoint event".to_string())?
        })?;
        if endpoint.origin() != base_url.origin() {
            return Err("MCP SSE endpoint origin does not match server URL".to_string());
        }
        let (sender, receiver) = crossbeam_channel::bounded::<Value>(64);
        let sse_task = self.runtime.spawn(
            SseFramePump {
                max_bytes: MAX_EVENT_BYTES,
            }
            .pump(response, leftover, sender),
        );
        let sink = Arc::clone(&writer);
        let writer_task = self.runtime.spawn_blocking(move || {
            let io = JsonRpcIo {
                max_bytes: MAX_EVENT_BYTES,
            };
            while let Ok(frame) = receiver.recv() {
                let mut out = sink.lock().unwrap_or_else(|error| error.into_inner());
                if io.write_frame(&mut *out, &frame).is_err() {
                    break;
                }
            }
        });
        let result = SseStdinPump {
            relay: self.relay,
            endpoint: endpoint.as_str(),
            url: self.url,
            headers: self.headers,
            header_env: self.header_env,
            bearer_env: self.bearer_env,
            auth: self.auth,
        }
        .pump(reader, &writer);
        sse_task.abort();
        drop(writer_task);
        result
    }
}

struct SseStdinPump<'a> {
    relay: &'a HttpRelay,
    endpoint: &'a str,
    url: &'a str,
    headers: &'a BTreeMap<String, String>,
    header_env: &'a BTreeMap<String, String>,
    bearer_env: Option<&'a str>,
    auth: &'a McpAuthSpec,
}

impl SseStdinPump<'_> {
    fn pump<W: Write>(
        &self,
        reader: &mut dyn BufRead,
        writer: &Arc<Mutex<W>>,
    ) -> Result<(), String> {
        let io = JsonRpcIo {
            max_bytes: MAX_EVENT_BYTES,
        };
        let mut line = String::new();
        loop {
            let count = io.read_bounded_line(reader, &mut line)?;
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
                    let mut out = writer.lock().unwrap_or_else(|error| error.into_inner());
                    io.write_error(&mut *out, None, format!("invalid JSON-RPC input: {error}"))?;
                    continue;
                }
            };
            let request_id = message.get("id").cloned();
            match self.relay.post_http(
                self.endpoint,
                self.url,
                self.headers,
                self.header_env,
                self.bearer_env,
                self.auth,
                trimmed,
            ) {
                Ok(frames) => {
                    if !frames.is_empty() {
                        let mut out = writer.lock().unwrap_or_else(|error| error.into_inner());
                        for frame in frames {
                            io.write_frame(&mut *out, &frame)?;
                        }
                    }
                }
                Err(error) => {
                    if let Some(id) = request_id {
                        let mut out = writer.lock().unwrap_or_else(|error| error.into_inner());
                        io.write_error(&mut *out, Some(id), error)?;
                    }
                }
            }
        }
        Ok(())
    }
}
