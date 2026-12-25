use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};
use vmux_api::protocol::{AgentNotify, AgentPayload, AgentRequest, ProcessId};
use vmux_ecs::ProcessAnchor;
use vmux_ecs::cli::CliWake;
use vmux_feature::manifest::{FeatureManifest, FeatureManifestSource, FeaturePlugin};
use vmux_tool::{AddedTool, ToolCommand, ToolDispatchSet};

use crate::disclosure::ToolDisclosureMode;
use crate::protocol::{McpConfig, McpInput, McpOutput, McpPlugin, McpRuntime, McpServer, McpSet};

struct SampleFeature;

impl FeatureManifestSource for SampleFeature {
    const SOURCE: &'static str = r#"(
        tools: [
            (
                name: "demo_notify",
                description: "Send an eager notification.",
                disclosure: eager,
                group: Some("command"),
                input_schema: (
                    type: Object,
                    properties: {
                        "title": (type: String),
                    },
                ),
            ),
            (
                name: "simulator_tap",
                description: "Tap the simulator at x,y coordinates. Second sentence with details.",
                input_schema: (
                    type: Object,
                    required: ["x", "y"],
                    properties: {
                        "x": (type: Integer, minimum: Some(0)),
                        "y": (type: Integer, minimum: Some(0)),
                    },
                ),
            ),
            (
                name: "read_terminal",
                description: "Read visible scrollback text from a terminal.",
                availability: without_acp_terminals,
                group: Some("terminal"),
                input_schema: (
                    type: Object,
                    required: ["terminal"],
                    properties: {
                        "terminal": (type: String),
                    },
                ),
            ),
            (
                name: "browser_scroll",
                description: "Scroll the visible browser page smoothly.",
                input_schema: (
                    type: Object,
                    required: ["delta"],
                    properties: {
                        "delta": (type: Integer),
                    },
                ),
            ),
        ],
    )"#;

    fn cache() -> &'static std::sync::OnceLock<FeatureManifest> {
        static CACHE: std::sync::OnceLock<FeatureManifest> = std::sync::OnceLock::new();
        &CACHE
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct SimulatorTapTool {
    x: u32,
    y: u32,
}

#[derive(Resource, Default)]
struct CapturedCommands(Vec<(AgentRequest, Option<ProcessId>)>);

struct SampleToolPlugin;

impl Plugin for SampleToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::<SampleFeature>::default(),
            vmux_tool::ToolInputPlugin::<SimulatorTapTool>::default(),
        ))
        .init_resource::<CapturedCommands>()
        .add_systems(Update, dispatch_simulator_tap.in_set(ToolDispatchSet))
        .add_systems(
            Update,
            intercept_tool_command
                .after(ToolDispatchSet)
                .before(McpSet::PrepareTasks),
        );
    }
}

fn dispatch_simulator_tap(
    mut commands: Commands,
    requests: Query<(Entity, &SimulatorTapTool), AddedTool<SimulatorTapTool>>,
) {
    for (entity, args) in &requests {
        let encoded = AgentRequest::try_from(AgentPayload(&AgentNotify {
            title: Some(format!("tap:{},{}", args.x, args.y)),
            body: None,
        }));
        commands.entity(entity).insert(ToolCommand(encoded));
    }
}

fn intercept_tool_command(
    mut commands: Commands,
    mut captured: ResMut<CapturedCommands>,
    requests: Query<(Entity, Option<&ProcessAnchor>, &ToolCommand), Added<ToolCommand>>,
) {
    for (entity, anchor, command) in &requests {
        if let Ok(request) = &command.0 {
            captured
                .0
                .push((request.clone(), anchor.map(|anchor| anchor.0)));
        }
        commands.entity(entity).remove::<ToolCommand>();
    }
}

struct McpHarness {
    app: App,
    _runtime: tokio::runtime::Runtime,
}

impl McpHarness {
    fn new(mode: ToolDisclosureMode, config: McpConfig) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let mut app = App::new();
        app.insert_resource(mode)
            .insert_resource(CliWake::current())
            .add_plugins((
                vmux_feature::RegistryPlugin,
                FeaturePlugin::<crate::Feature>::default(),
                vmux_tool::ToolRegistryPlugin,
                McpPlugin,
                SampleToolPlugin,
            ));
        app.insert_resource(vmux_ecs::TokioRuntime::from_handle(
            runtime.handle().clone(),
        ));
        app.world_mut().spawn((
            Name::new("Test MCP runtime"),
            McpRuntime(runtime.handle().clone()),
        ));
        app.world_mut()
            .spawn((Name::new("Test MCP server"), McpServer::default(), config));
        app.finish();
        app.cleanup();
        app.update();
        Self {
            app,
            _runtime: runtime,
        }
    }

    fn default_config() -> McpConfig {
        McpConfig {
            anchor: Some(ProcessId([7; 16])),
            profile: None,
            acp_session: false,
            acp_terminals: false,
            run_block_timeout: Duration::from_secs(30),
            shell: String::new(),
            external_only: false,
            gateway: None,
        }
    }

    fn send(&mut self, request: Value) -> Value {
        self.app.world_mut().write_message(McpInput(request));
        for _ in 0..200 {
            self.app.update();
            let responses = self
                .app
                .world_mut()
                .resource_mut::<Messages<McpOutput>>()
                .drain()
                .map(|McpOutput(value)| value)
                .collect::<Vec<_>>();
            if let Some(response) = responses.into_iter().next() {
                return response;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("timed out waiting for MCP output");
    }

    fn send_without_output(&mut self, request: Value) {
        self.app.world_mut().write_message(McpInput(request));
        self.app.update();
    }
}

fn bundled_tool_definitions() -> Vec<vmux_tool::ToolDefinition> {
    let crates_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap();
    let mut manifests = Vec::new();
    for group in ["product/feature", "product", "sdk", "product/app"] {
        let mut entries = std::fs::read_dir(crates_dir.join(group))
            .unwrap()
            .flatten()
            .map(|entry| entry.path().join("src/vmux.ron"))
            .filter(|path| path.is_file())
            .collect::<Vec<_>>();
        entries.sort();
        for path in entries {
            let manifest = FeatureManifest::parse(&std::fs::read_to_string(&path).unwrap());
            if !manifest.tools.is_empty() {
                manifests.push(manifest);
            }
        }
    }
    let mut definitions = Vec::new();
    for manifest in manifests {
        for tool in manifest.tools {
            let group = tool.resolved_group();
            definitions.push(vmux_tool::ToolDefinition {
                name: tool.name,
                description: tool.description,
                input_schema: tool.input_schema,
                disclosure: tool.disclosure,
                group,
            });
        }
    }
    definitions
}

#[test]
fn disclosure_mode_resolves_flag_and_env_var() {
    assert_eq!(
        ToolDisclosureMode::from_env_and_flag(false, None),
        ToolDisclosureMode::Compact
    );
    assert_eq!(
        ToolDisclosureMode::from_env_and_flag(true, None),
        ToolDisclosureMode::Full
    );
    assert_eq!(
        ToolDisclosureMode::from_env_and_flag(false, Some("1")),
        ToolDisclosureMode::Full
    );
    assert_eq!(
        ToolDisclosureMode::from_env_and_flag(false, Some("TRUE")),
        ToolDisclosureMode::Full
    );
    assert_eq!(
        ToolDisclosureMode::from_env_and_flag(false, Some("0")),
        ToolDisclosureMode::Compact
    );
}

#[test]
fn compact_mode_significantly_reduces_bundled_tool_payload() {
    let all = bundled_tool_definitions();
    assert!(
        all.len() >= 40,
        "expected bundled manifests to declare >= 40 tools, found {}",
        all.len()
    );
    let compact = crate::disclosure::DisclosureCatalog(&all).compact_tools();

    let full_bytes = serde_json::to_vec(&json!({ "tools": all })).unwrap().len();
    let compact_bytes = serde_json::to_vec(&json!({ "tools": compact }))
        .unwrap()
        .len();
    let reduction = 1.0 - (compact_bytes as f64 / full_bytes as f64);
    println!(
        "MCP tool payload: full={} tools ({} bytes), compact={} tools ({} bytes), reduction={:.1}%",
        all.len(),
        full_bytes,
        compact.len(),
        compact_bytes,
        reduction * 100.0
    );

    assert!(
        reduction >= 0.85,
        "expected >=85% upfront payload reduction; full={full_bytes} bytes, compact={compact_bytes} bytes, reduction={:.1}%",
        reduction * 100.0
    );

    let names: Vec<&str> = compact.iter().map(|tool| tool.name.as_str()).collect();
    assert!(names.contains(&ToolDisclosureMode::LIST_TOOLS));
    assert!(names.contains(&ToolDisclosureMode::DESCRIBE_TOOLS));
    assert!(names.contains(&ToolDisclosureMode::CALL_TOOL));
    assert!(!names.contains(&"simulator_screenshot"));
    assert!(!names.contains(&"simulator_tap"));
    assert!(!names.contains(&"bookmark_list"));
    assert!(!names.contains(&"update_layout"));
    assert!(!names.contains(&"vault_status"));
    assert!(!names.contains(&"get_settings"));
}

#[test]
fn compact_and_full_modes_control_tools_list_output() {
    let mut compact = McpHarness::new(ToolDisclosureMode::Compact, McpHarness::default_config());
    let response = compact.send(json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/list"
    }));
    let names = response["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        vec![
            "demo_notify",
            ToolDisclosureMode::LIST_TOOLS,
            ToolDisclosureMode::DESCRIBE_TOOLS,
            ToolDisclosureMode::CALL_TOOL,
        ]
    );
    let list_tool = response["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == ToolDisclosureMode::LIST_TOOLS)
        .unwrap();
    let group_hint = list_tool["inputSchema"]["properties"]["group"]["description"]
        .as_str()
        .unwrap();
    assert_eq!(
        group_hint,
        "Optional tool group filter (e.g. browser, command, connector, simulator, terminal)."
    );

    let mut full = McpHarness::new(ToolDisclosureMode::Full, McpHarness::default_config());
    let response = full.send(json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/list"
    }));
    let names = response["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert!(names.contains(&"demo_notify"));
    assert!(names.contains(&"simulator_tap"));
    assert!(names.contains(&"read_terminal"));
    assert!(names.contains(&"browser_scroll"));
    assert!(!names.contains(&ToolDisclosureMode::LIST_TOOLS));
}

#[test]
fn vmux_list_tools_filters_by_group_query_and_availability() {
    let mut config = McpHarness::default_config();
    config.acp_terminals = true;
    let mut harness = McpHarness::new(ToolDisclosureMode::Compact, config);

    let all = harness.send(json!({
        "jsonrpc": "2.0",
        "id": 10,
        "method": "tools/call",
        "params": {
            "name": "vmux_list_tools",
            "arguments": {}
        }
    }));
    let payload: Value =
        serde_json::from_str(all["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert!(payload["groups"].get("terminal").is_none());
    let simulator_entries = payload["groups"]["simulator"].as_array().unwrap();
    assert_eq!(simulator_entries.len(), 1);
    assert_eq!(simulator_entries[0]["name"], "simulator_tap");
    assert_eq!(simulator_entries[0]["group"], "simulator");
    assert_eq!(
        simulator_entries[0]["summary"],
        "Tap the simulator at x,y coordinates."
    );
    assert!(simulator_entries[0].get("inputSchema").is_none());

    let by_group = harness.send(json!({
        "jsonrpc": "2.0",
        "id": 11,
        "method": "tools/call",
        "params": {
            "name": "vmux_list_tools",
            "arguments": { "group": "browser" }
        }
    }));
    let payload: Value =
        serde_json::from_str(by_group["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(payload["matched"], 1);
    assert_eq!(payload["groups"]["browser"][0]["name"], "browser_scroll");

    let by_query = harness.send(json!({
        "jsonrpc": "2.0",
        "id": 12,
        "method": "tools/call",
        "params": {
            "name": "vmux_list_tools",
            "arguments": { "query": "COORDINATES" }
        }
    }));
    let payload: Value =
        serde_json::from_str(by_query["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(payload["matched"], 1);
    assert_eq!(payload["groups"]["simulator"][0]["name"], "simulator_tap");
}

#[test]
fn vmux_describe_tools_returns_schemas_and_errors_for_unknown() {
    let mut harness = McpHarness::new(ToolDisclosureMode::Compact, McpHarness::default_config());

    let response = harness.send(json!({
        "jsonrpc": "2.0",
        "id": 20,
        "method": "tools/call",
        "params": {
            "name": "vmux_describe_tools",
            "arguments": { "names": ["simulator_tap", "browser_scroll"] }
        }
    }));
    assert!(response["result"].get("isError").is_none());
    let payload: Value =
        serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let tools = payload["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 2);
    assert_eq!(tools[0]["name"], "simulator_tap");
    assert_eq!(tools[0]["group"], "simulator");
    assert_eq!(tools[0]["disclosure"], "lazy");
    assert_eq!(tools[0]["inputSchema"]["required"], json!(["x", "y"]));
    assert_eq!(tools[1]["name"], "browser_scroll");

    let unknown = harness.send(json!({
        "jsonrpc": "2.0",
        "id": 21,
        "method": "tools/call",
        "params": {
            "name": "vmux_describe_tools",
            "arguments": { "names": ["does_not_exist"] }
        }
    }));
    assert_eq!(unknown["result"]["isError"], true);
    assert!(
        unknown["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("does_not_exist")
    );

    let empty = harness.send(json!({
        "jsonrpc": "2.0",
        "id": 22,
        "method": "tools/call",
        "params": {
            "name": "vmux_describe_tools",
            "arguments": { "names": [] }
        }
    }));
    assert_eq!(empty["result"]["isError"], true);
}

#[test]
fn vmux_call_tool_dispatches_identically_to_direct_call_and_validates() {
    let mut config = McpHarness::default_config();
    config.acp_terminals = true;
    let mut harness = McpHarness::new(ToolDisclosureMode::Compact, config);

    harness.send_without_output(json!({
        "jsonrpc": "2.0",
        "id": 30,
        "method": "tools/call",
        "params": {
            "name": "simulator_tap",
            "arguments": { "x": 12, "y": 34 }
        }
    }));
    harness.send_without_output(json!({
        "jsonrpc": "2.0",
        "id": 31,
        "method": "tools/call",
        "params": {
            "name": "vmux_call_tool",
            "arguments": {
                "name": "simulator_tap",
                "arguments": { "x": 12, "y": 34 }
            }
        }
    }));

    let captured = &harness.app.world().resource::<CapturedCommands>().0;
    assert_eq!(captured.len(), 2);
    assert_eq!(captured[0], captured[1]);
    assert_eq!(captured[0].1, Some(ProcessId([7; 16])));

    let invalid_args = harness.send(json!({
        "jsonrpc": "2.0",
        "id": 32,
        "method": "tools/call",
        "params": {
            "name": "vmux_call_tool",
            "arguments": {
                "name": "simulator_tap",
                "arguments": { "x": 12 }
            }
        }
    }));
    assert_eq!(invalid_args["result"]["isError"], true);

    let bad_shape = harness.send(json!({
        "jsonrpc": "2.0",
        "id": 33,
        "method": "tools/call",
        "params": {
            "name": "vmux_call_tool",
            "arguments": {
                "name": "simulator_tap",
                "arguments": "not-an-object"
            }
        }
    }));
    assert_eq!(bad_shape["result"]["isError"], true);

    let unknown_tool = harness.send(json!({
        "jsonrpc": "2.0",
        "id": 34,
        "method": "tools/call",
        "params": {
            "name": "vmux_call_tool",
            "arguments": {
                "name": "nonexistent_tool",
                "arguments": {}
            }
        }
    }));
    assert_eq!(unknown_tool["result"]["isError"], true);
    assert!(
        unknown_tool["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("unknown tool")
    );

    let unavailable = harness.send(json!({
        "jsonrpc": "2.0",
        "id": 35,
        "method": "tools/call",
        "params": {
            "name": "vmux_call_tool",
            "arguments": {
                "name": "read_terminal",
                "arguments": { "terminal": "1" }
            }
        }
    }));
    assert_eq!(unavailable["result"]["isError"], true);
    assert!(
        unavailable["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("unavailable for ACP sessions")
    );

    let recursive = harness.send(json!({
        "jsonrpc": "2.0",
        "id": 36,
        "method": "tools/call",
        "params": {
            "name": "vmux_call_tool",
            "arguments": {
                "name": "vmux_list_tools"
            }
        }
    }));
    assert_eq!(recursive["result"]["isError"], true);
}

#[test]
fn external_only_compact_gateway_lists_describes_and_calls_external_tools() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let url = format!("http://127.0.0.1:{port}/mcp");
    let server_thread = std::thread::spawn(move || {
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
                "tools/list" => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "tools": [{
                            "name": "search_pages",
                            "description": "Search Notion pages by query.",
                            "inputSchema": {
                                "type": "object",
                                "required": ["query"],
                                "properties": { "query": { "type": "string" } }
                            }
                        }]
                    }
                }),
                "tools/call" => {
                    assert_eq!(msg["params"]["name"], "search_pages");
                    assert_eq!(msg["params"]["arguments"]["query"], "roadmap");
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": "Q4 Roadmap" }]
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
    });

    let dir = tempfile::tempdir().unwrap();
    let config_dir = dir.path().join("config");
    std::fs::create_dir_all(&config_dir).unwrap();
    let mut cfg = crate::McpConfigFile::default();
    cfg.servers.insert(
        "notion".into(),
        crate::McpServerOverride::Define(crate::McpServerSpec::Http {
            url,
            headers: BTreeMap::new(),
            header_env: BTreeMap::new(),
            bearer_token_env_var: None,
            auth: crate::McpAuthSpec::None,
            enabled: true,
            agents: Vec::new(),
            disclosure: crate::McpDisclosure::Compact,
        }),
    );
    std::fs::write(config_dir.join("mcp.ron"), String::try_from(&cfg).unwrap()).unwrap();

    let gateway = crate::McpGatewayHandle::spawn(crate::McpGateway::at_dir(
        "test",
        dir.path().to_path_buf(),
        None,
        Some(vec!["notion".into()]),
    ));
    let mut harness = McpHarness::new(
        ToolDisclosureMode::Compact,
        McpConfig {
            external_only: true,
            gateway: Some(gateway),
            ..McpHarness::default_config()
        },
    );

    let initial = harness.send(json!({
        "jsonrpc": "2.0",
        "id": 100,
        "method": "tools/list",
        "params": {}
    }));
    let initial_names: Vec<&str> = initial["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        initial_names,
        vec!["vmux_list_tools", "vmux_describe_tools", "vmux_call_tool"]
    );

    let listed = harness.send(json!({
        "jsonrpc": "2.0",
        "id": 101,
        "method": "tools/call",
        "params": {
            "name": "vmux_list_tools",
            "arguments": { "group": "notion" }
        }
    }));
    let listed_payload: Value =
        serde_json::from_str(listed["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(listed_payload["matched"], 1);
    assert_eq!(
        listed_payload["groups"]["notion"][0]["name"],
        "notion__search_pages"
    );

    let described = harness.send(json!({
        "jsonrpc": "2.0",
        "id": 102,
        "method": "tools/call",
        "params": {
            "name": "vmux_describe_tools",
            "arguments": { "names": ["notion__search_pages"] }
        }
    }));
    let described_payload: Value =
        serde_json::from_str(described["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(
        described_payload["tools"][0]["inputSchema"]["required"],
        json!(["query"])
    );

    let called = harness.send(json!({
        "jsonrpc": "2.0",
        "id": 103,
        "method": "tools/call",
        "params": {
            "name": "vmux_call_tool",
            "arguments": {
                "name": "notion__search_pages",
                "arguments": { "query": "roadmap" }
            }
        }
    }));
    assert_eq!(called["result"]["content"][0]["text"], "Q4 Roadmap");

    server_thread.join().unwrap();
}

#[test]
fn external_only_rejects_builtin_tool_calls_directly_and_via_call_tool() {
    let mut harness = McpHarness::new(
        ToolDisclosureMode::Compact,
        McpConfig {
            external_only: true,
            ..McpHarness::default_config()
        },
    );

    let direct = harness.send(json!({
        "jsonrpc": "2.0",
        "id": 201,
        "method": "tools/call",
        "params": {
            "name": "simulator_tap",
            "arguments": { "x": 1, "y": 2 }
        }
    }));
    assert_eq!(direct["result"]["isError"], true);
    assert!(
        direct["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("external-only")
    );

    let via_meta = harness.send(json!({
        "jsonrpc": "2.0",
        "id": 202,
        "method": "tools/call",
        "params": {
            "name": "vmux_call_tool",
            "arguments": {
                "name": "simulator_tap",
                "arguments": { "x": 1, "y": 2 }
            }
        }
    }));
    assert_eq!(via_meta["result"]["isError"], true);
    assert!(
        via_meta["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("external-only")
    );

    assert!(
        harness
            .app
            .world()
            .resource::<CapturedCommands>()
            .0
            .is_empty()
    );
}
