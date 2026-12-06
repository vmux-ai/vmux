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
    std::fs::write(config_dir.join("mcp.ron"), config.encode().unwrap()).unwrap();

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
