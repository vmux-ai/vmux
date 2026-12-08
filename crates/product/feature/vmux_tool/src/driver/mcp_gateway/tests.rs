use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;

use serde_json::{Value, json};

use super::*;
use crate::mcp_config::{
    McpAuthSpec, McpConfigFile, McpDisclosure, McpServerOverride, McpServerSpec,
};

#[test]
fn gateway_lazily_lists_caches_filters_and_calls_http_external_server() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let url = format!("http://127.0.0.1:{port}/mcp");

    let server_thread = std::thread::spawn(move || {
        let mut list_count = 0usize;
        for _ in 0..4 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 8192];
            let count = stream.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..count]);
            let body_text = req.split("\r\n\r\n").nth(1).unwrap_or("");
            let msg: Value = serde_json::from_str(body_text).unwrap();
            let method = msg["method"].as_str().unwrap_or("");
            let id = msg.get("id").cloned();
            let reply = match method {
                "initialize" => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": { "protocolVersion": "2025-11-25", "capabilities": { "tools": {} } }
                }),
                "notifications/initialized" => {
                    let resp =
                        "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    stream.write_all(resp.as_bytes()).unwrap();
                    continue;
                }
                "tools/list" => {
                    list_count += 1;
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "tools": [{
                                "name": "list_issues",
                                "description": "List Linear issues for a team.",
                                "inputSchema": {
                                    "type": "object",
                                    "properties": { "team": { "type": "string" } }
                                }
                            }]
                        }
                    })
                }
                "tools/call" => {
                    assert_eq!(msg["params"]["name"], "list_issues");
                    assert_eq!(msg["params"]["arguments"]["team"], "VMX");
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": "VMX-288" }]
                        }
                    })
                }
                other => panic!("unexpected method: {other}"),
            };
            let body = reply.to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(resp.as_bytes()).unwrap();
        }
        assert_eq!(list_count, 1);
    });

    let dir = tempfile::tempdir().unwrap();
    let config_dir = dir.path().join("config");
    std::fs::create_dir_all(&config_dir).unwrap();
    let mut config = McpConfigFile::default();
    config.servers.insert(
        "linear".into(),
        McpServerOverride::Define(McpServerSpec::Http {
            url,
            headers: BTreeMap::new(),
            header_env: BTreeMap::new(),
            bearer_token_env_var: None,
            auth: McpAuthSpec::None,
            enabled: true,
            agents: Vec::new(),
            disclosure: McpDisclosure::Compact,
        }),
    );
    std::fs::write(
        config_dir.join("mcp.ron"),
        crate::McpConfigFileOps(&config).encode().unwrap(),
    )
    .unwrap();

    let handle = McpGatewayHandle::spawn(McpGateway::at_dir(
        "test",
        dir.path().to_path_buf(),
        None,
        Some(vec!["linear".into()]),
    ));

    let skipped = handle.list_tools(Some("browser".into()));
    assert!(skipped.tools.is_empty());
    assert_eq!(skipped.configured_servers, vec!["linear"]);

    let first = handle.list_tools(Some("linear".into()));
    assert_eq!(first.tools.len(), 1);
    assert_eq!(first.tools[0].name, "linear__list_issues");
    assert_eq!(first.tools[0].server, "linear");

    let cached = handle.list_tools(None);
    assert_eq!(cached.tools.len(), 1);

    let result = handle
        .call_tool("linear__list_issues".into(), json!({ "team": "VMX" }))
        .unwrap();
    assert_eq!(result["content"][0]["text"], "VMX-288");

    server_thread.join().unwrap();
}

#[test]
fn dropping_sse_gateway_closes_underlying_stream_socket_promptly() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let sse_url = format!("http://127.0.0.1:{port}/sse");
    let (closed_tx, closed_rx) = std::sync::mpsc::channel::<bool>();

    let server_thread = std::thread::spawn(move || {
        let (mut sse_stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 4096];
        let _ = sse_stream.read(&mut buf).unwrap();
        sse_stream
            .write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n",
            )
            .unwrap();
        let endpoint = "event: endpoint\ndata: /messages\n\n";
        let ep_chunk = format!("{:x}\r\n{endpoint}\r\n", endpoint.len());
        sse_stream.write_all(ep_chunk.as_bytes()).unwrap();
        sse_stream.flush().unwrap();

        for _ in 0..3 {
            let (mut post_stream, _) = listener.accept().unwrap();
            post_stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut raw = Vec::new();
            let mut chunk = [0u8; 4096];
            let header_end = loop {
                let count = post_stream.read(&mut chunk).unwrap();
                assert!(count > 0, "unexpected EOF reading POST headers");
                raw.extend_from_slice(&chunk[..count]);
                if let Some(pos) = raw.windows(4).position(|window| window == b"\r\n\r\n") {
                    break pos + 4;
                }
            };
            let headers = String::from_utf8_lossy(&raw[..header_end]);
            let content_len = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())
                        .flatten()
                })
                .unwrap_or(0);
            while raw.len() < header_end + content_len {
                let count = post_stream.read(&mut chunk).unwrap();
                assert!(count > 0, "unexpected EOF reading POST body");
                raw.extend_from_slice(&chunk[..count]);
            }
            let body_text =
                std::str::from_utf8(&raw[header_end..header_end + content_len]).unwrap();
            let msg: Value = serde_json::from_str(body_text).unwrap();
            let method = msg["method"].as_str().unwrap_or("");
            let id = msg.get("id").cloned();
            post_stream
                .write_all(
                    b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
            let reply = match method {
                "initialize" => Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": { "protocolVersion": "2025-11-25", "capabilities": { "tools": {} } }
                })),
                "notifications/initialized" => None,
                "tools/list" => Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "tools": [{
                            "name": "ping",
                            "description": "Ping SSE server.",
                            "inputSchema": { "type": "object" }
                        }]
                    }
                })),
                other => panic!("unexpected SSE method: {other}"),
            };
            if let Some(reply) = reply {
                let frame = format!("event: message\ndata: {reply}\n\n");
                let chunk = format!("{:x}\r\n{frame}\r\n", frame.len());
                sse_stream.write_all(chunk.as_bytes()).unwrap();
                sse_stream.flush().unwrap();
            }
        }

        sse_stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut probe = [0u8; 64];
        let closed = match sse_stream.read(&mut probe) {
            Ok(0) => true,
            Err(error) => !matches!(
                error.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ),
            Ok(_) => false,
        };
        let _ = closed_tx.send(closed);
    });

    let dir = tempfile::tempdir().unwrap();
    let config_dir = dir.path().join("config");
    std::fs::create_dir_all(&config_dir).unwrap();
    let mut config = McpConfigFile::default();
    config.servers.insert(
        "sse-srv".into(),
        McpServerOverride::Define(McpServerSpec::Sse {
            url: sse_url,
            headers: BTreeMap::new(),
            header_env: BTreeMap::new(),
            bearer_token_env_var: None,
            auth: McpAuthSpec::None,
            enabled: true,
            agents: Vec::new(),
            disclosure: McpDisclosure::Compact,
        }),
    );
    std::fs::write(
        config_dir.join("mcp.ron"),
        crate::McpConfigFileOps(&config).encode().unwrap(),
    )
    .unwrap();

    let handle = McpGatewayHandle::spawn(McpGateway::at_dir(
        "test",
        dir.path().to_path_buf(),
        None,
        Some(vec!["sse-srv".into()]),
    ));

    let listed = handle.list_tools(Some("sse-srv".into()));
    assert_eq!(listed.tools.len(), 1);
    assert_eq!(listed.tools[0].name, "sse-srv__ping");

    drop(handle);

    let closed = closed_rx
        .recv_timeout(Duration::from_secs(4))
        .expect("server should observe SSE socket closure");
    assert!(closed, "dropping SSE gateway must close the SSE TCP socket");
    server_thread.join().unwrap();
}
