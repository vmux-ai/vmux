use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::Path;

use serde_json::{Value, json};
use vmux_ecs::JsonArguments;
use vmux_ecs::cli::{CliInvocation, CliOutcome};
use vmux_feature::CliCommandPlugin;
use vmux_tool::ToolCommandFallback;

use super::*;

const MANIFEST_SOURCE: &str = r#"(
    cli: Some((
        commands: [(
            id: "test.domain",
            name: "domain",
            commands: [
                (
                    id: "test.domain.run",
                    name: "run",
                    tool: Some("domain_run"),
                    arguments: [
                        (id: "target_id", index: Some(1), required: true, tool_arg: Some("id")),
                        (id: "delta", long: Some("delta"), arg_type: Int),
                        (id: "limit", long: Some("limit"), arg_type: Uint),
                        (id: "strict", long: Some("strict"), arg_type: Bool),
                        (id: "clear", long: Some("clear"), flag: true, arg_type: Flag),
                        (id: "json", long: Some("json"), flag: true),
                    ],
                ),
            ],
        )],
    )),
)"#;

#[vmux_feature::cli_command("test.typed.sample")]
#[derive(Component, Debug, PartialEq, Eq)]
struct TypedSampleCommand {
    label: String,
    count: Option<u32>,
    force: bool,
}

fn dispatch(command: &str, pairs: &[(&str, &[&str])]) -> (App, Entity) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let _entered = runtime.enter();
    let mut app = App::new();
    app.insert_resource(vmux_ecs::cli::CliWake::current())
        .add_plugins((
            vmux_ecs::time::TimePlugin,
            vmux_feature::RegistryPlugin,
            vmux_job::JobsPlugin,
            vmux_app::VmuxToolPlugin,
            RoutePlugin,
        ));
    let mut arguments = BTreeMap::new();
    for (key, values) in pairs {
        arguments.insert(
            (*key).to_string(),
            values.iter().map(OsString::from).collect(),
        );
    }
    let invocation = app
        .world_mut()
        .spawn(CliInvocation {
            command: command.to_string(),
            arguments,
        })
        .id();
    app.update();
    (app, invocation)
}

fn dispatch_with_manifest(command: &str, pairs: &[(&str, &[&str])]) -> (App, Entity) {
    let mut app = App::new();
    app.add_plugins(RoutePlugin);
    app.world_mut()
        .spawn(FeatureManifest::parse(MANIFEST_SOURCE));
    let mut arguments = BTreeMap::new();
    for (key, values) in pairs {
        arguments.insert(
            (*key).to_string(),
            values.iter().map(OsString::from).collect(),
        );
    }
    let invocation = app
        .world_mut()
        .spawn(CliInvocation {
            command: command.to_string(),
            arguments,
        })
        .id();
    app.update();
    (app, invocation)
}

fn routed_tool(app: &mut App) -> (String, Value, bool) {
    let mut query = app
        .world_mut()
        .query::<(&Name, &JsonArguments, Has<ToolCommandFallback>)>();
    let (name, args, fallback) = query.single(app.world()).unwrap();
    (name.as_str().to_string(), args.0.clone(), fallback)
}

#[test]
fn open_page_folds_container_variants_and_rejects_conflicting_flags() {
    let (mut app, _) = dispatch(
        "agent.layout.open_page",
        &[
            ("url", &["https://example.com"]),
            ("target", &["auto"]),
            ("direction", &["right"]),
            ("focus", &["true"]),
        ],
    );
    let (tool, args, fallback) = routed_tool(&mut app);
    assert_eq!(tool, "open_page");
    assert!(!fallback);
    assert_eq!(args["url"], "https://example.com");
    assert_eq!(args["direction"], "right");
    assert_eq!(args["focus"], true);

    for (target, expected) in [
        ("place", "open_in_place"),
        ("stack", "open_in_new_stack"),
        ("tab", "open_in_new_tab"),
        ("space", "open_in_new_space"),
    ] {
        let (mut app, _) = dispatch(
            "agent.layout.open_page",
            &[("url", &["https://example.com"]), ("target", &[target])],
        );
        let (tool, _, fallback) = routed_tool(&mut app);
        assert_eq!(tool, expected);
        assert!(fallback);
    }

    let (app, invocation) = dispatch(
        "agent.layout.open_page",
        &[("target", &["tab"]), ("direction", &["left"])],
    );
    assert!(
        app.world()
            .get::<CliOutcome>(invocation)
            .unwrap()
            .0
            .is_err()
    );
}

#[test]
fn ask_maps_question_and_multiple_options() {
    let (mut app, _) = dispatch(
        "agent.ask",
        &[
            ("question", &["Pick one"]),
            ("options", &["First", "Second", "Third"]),
        ],
    );
    let (tool, args, _) = routed_tool(&mut app);
    assert_eq!(tool, "request_user_choice");
    assert_eq!(args["question"], "Pick one");
    assert_eq!(args["options"], json!(["First", "Second", "Third"]));
}

#[test]
fn settings_set_parses_json_or_falls_back_to_string() {
    let (mut app, _) = dispatch(
        "agent.settings.set",
        &[("path", &["auto_update"]), ("value", &["false"])],
    );
    assert_eq!(routed_tool(&mut app).1["value"], json!(false));

    let (mut app, _) = dispatch(
        "agent.settings.set",
        &[("path", &["appearance.mode"]), ("value", &["dark"])],
    );
    assert_eq!(routed_tool(&mut app).1["value"], json!("dark"));

    let (mut app, _) = dispatch(
        "agent.settings.set",
        &[
            ("path", &["custom.code"]),
            ("value", &["123"]),
            ("string", &["true"]),
        ],
    );
    assert_eq!(routed_tool(&mut app).1["value"], json!("123"));
}

#[test]
fn bookmark_pin_accepts_uuid_or_url_positionally() {
    let (mut app, _) = dispatch(
        "agent.bookmark.pin",
        &[("target", &["https://vmux.ai"]), ("title", &["Vmux"])],
    );
    let (_, args, _) = routed_tool(&mut app);
    assert_eq!(args["url"], "https://vmux.ai");
    assert_eq!(args["title"], "Vmux");

    let (mut app, _) = dispatch("agent.bookmark.pin", &[("target", &["about:blank"])]);
    assert_eq!(routed_tool(&mut app).1["url"], "about:blank");

    let (mut app, _) = dispatch("agent.bookmark.pin", &[("target", &["bm-123"])]);
    assert_eq!(routed_tool(&mut app).1["uuid"], "bm-123");
}

#[test]
fn project_select_and_record_stop_resolve_relative_paths_against_cli_cwd() {
    let (mut app, _) = dispatch("agent.project.select", &[("path", &["."])]);
    let resolved = routed_tool(&mut app).1["path"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(Path::new(&resolved).is_absolute());

    let (mut app, _) = dispatch("agent.project.select", &[]);
    assert!(routed_tool(&mut app).1.get("path").is_none());

    let (mut app, _) = dispatch("agent.record.stop", &[("dir", &["captures"])]);
    let dir = routed_tool(&mut app).1["dir"].as_str().unwrap().to_string();
    assert!(Path::new(&dir).is_absolute());
    assert!(dir.ends_with("captures"));

    let (mut app, _) = dispatch("agent.record.stop", &[]);
    assert!(routed_tool(&mut app).1.get("dir").is_none());
}

#[test]
fn declarative_browser_routes_forward_typed_payloads() {
    let (mut app, _) = dispatch(
        "agent.browser.fill",
        &[
            ("ref", &["12"]),
            ("value", &["hello"]),
            ("submit", &["true"]),
            ("target", &["pane:2"]),
        ],
    );
    let (tool, args, _) = routed_tool(&mut app);
    assert_eq!(tool, "browser_fill");
    assert_eq!(
        args,
        json!({
            "ref": 12,
            "value": "hello",
            "submit": true,
            "target": "pane:2",
        })
    );

    let (mut app, _) = dispatch(
        "agent.browser.scroll",
        &[("delta", &["-300"]), ("ref", &["3"])],
    );
    let (tool, args, _) = routed_tool(&mut app);
    assert_eq!(tool, "browser_scroll");
    assert_eq!(args, json!({ "delta": -300, "ref": 3 }));
}

#[test]
fn forwards_typed_arguments_aliases_and_flags_and_omits_absent_flags() {
    let (mut app, _) = dispatch_with_manifest(
        "test.domain.run",
        &[
            ("target_id", &["abc"]),
            ("delta", &["-300"]),
            ("limit", &["42"]),
            ("strict", &["false"]),
            ("clear", &["true"]),
            ("json", &["true"]),
        ],
    );
    let (tool, args, _) = routed_tool(&mut app);
    assert_eq!(tool, "domain_run");
    assert_eq!(
        args,
        json!({
            "id": "abc",
            "delta": -300,
            "limit": 42,
            "strict": false,
            "clear": true,
        })
    );

    let (mut app, _) = dispatch_with_manifest("test.domain.run", &[("target_id", &["only"])]);
    let (_, args, _) = routed_tool(&mut app);
    assert_eq!(args, json!({ "id": "only" }));
}

#[test]
fn rejects_invalid_int_uint_bool_and_missing_required_arguments() {
    for (pairs, expected) in [
        (&[][..], "missing required argument: target_id"),
        (
            &[("target_id", &["ok"][..]), ("delta", &["nope"][..])][..],
            "invalid --delta value: nope",
        ),
        (
            &[("target_id", &["ok"][..]), ("limit", &["-5"][..])][..],
            "invalid --limit value: -5",
        ),
        (
            &[("target_id", &["ok"][..]), ("strict", &["maybe"][..])][..],
            "invalid --strict value: maybe",
        ),
    ] {
        let (app, invocation) = dispatch_with_manifest("test.domain.run", pairs);
        let error = app
            .world()
            .get::<CliOutcome>(invocation)
            .unwrap()
            .0
            .as_ref()
            .unwrap_err();
        assert!(
            error.contains(expected),
            "expected `{expected}` in `{error}`"
        );
    }
}

fn dispatch_typed(command: &str, pairs: &[(&str, &[&str])], register: bool) -> (App, Entity) {
    let mut app = App::new();
    app.add_plugins(RoutePlugin);
    if register {
        app.add_plugins((
            CliCommandPlugin {
                registrations: &[TypedSampleCommand::REGISTRATION],
            },
            CliCommandPlugin {
                registrations: &[TypedSampleCommand::REGISTRATION],
            },
        ));
    }
    let mut arguments = BTreeMap::new();
    for (key, values) in pairs {
        arguments.insert(
            (*key).to_string(),
            values.iter().map(OsString::from).collect(),
        );
    }
    let invocation = app
        .world_mut()
        .spawn(CliInvocation {
            command: command.to_string(),
            arguments,
        })
        .id();
    app.update();
    (app, invocation)
}

#[test]
fn typed_cli_command_macro_inserts_component_and_reports_parse_errors() {
    let (mut app, invocation) = dispatch_typed(
        "test.typed.sample",
        &[("label", &["hi"]), ("count", &["7"]), ("force", &["true"])],
        true,
    );
    assert_eq!(
        app.world().get::<TypedSampleCommand>(invocation),
        Some(&TypedSampleCommand {
            label: "hi".to_string(),
            count: Some(7),
            force: true,
        })
    );
    assert_eq!(
        app.world_mut()
            .query::<&RegisteredCliCommand>()
            .iter(app.world())
            .filter(|entry| entry.command == "test.typed.sample")
            .count(),
        1
    );

    let (unregistered, invocation) = dispatch_typed(
        "test.typed.sample",
        &[("label", &["hi"]), ("count", &["7"])],
        false,
    );
    assert!(
        unregistered
            .world()
            .get::<TypedSampleCommand>(invocation)
            .is_none()
    );

    let (app, invocation) = dispatch_typed("test.typed.sample", &[("count", &["7"])], true);
    let error = app
        .world()
        .get::<CliOutcome>(invocation)
        .unwrap()
        .0
        .as_ref()
        .unwrap_err();
    assert!(error.contains("missing required argument: label"));

    let (app, invocation) = dispatch_typed(
        "test.typed.sample",
        &[("label", &["hi"]), ("count", &["bad"])],
        true,
    );
    let error = app
        .world()
        .get::<CliOutcome>(invocation)
        .unwrap()
        .0
        .as_ref()
        .unwrap_err();
    assert!(error.contains("invalid count value: bad"));
}

#[test]
fn declarative_transforms_handle_out_file_input_file_json_payload_and_timeout() {
    let dir = vmux_test::TestTempDir::new("vmux-cli-route").unwrap();
    let note_file = dir.path().join("note.md");
    std::fs::write(&note_file, "hello from file").unwrap();
    let layout_file = dir.path().join("layout.json");
    std::fs::write(&layout_file, r#"{"tabs":[]}"#).unwrap();

    let (mut app, _) = dispatch(
        "agent.screenshot",
        &[("target", &["pane:1"]), ("out", &["/tmp/out.png"])],
    );
    let mut query = app
        .world_mut()
        .query::<(&Name, &JsonArguments, &CliToolRequest)>();
    let (name, args, req) = query.single(app.world()).unwrap();
    assert_eq!(name.as_str(), "screenshot");
    assert_eq!(args.0, json!({ "target": "pane:1" }));
    assert_eq!(req.out_path.as_deref(), Some(Path::new("/tmp/out.png")));

    let (mut app, _) = dispatch(
        "agent.knowledge.write",
        &[
            ("title", &["Daily"]),
            ("file", &[note_file.to_str().unwrap()]),
        ],
    );
    let (tool, args, _) = routed_tool(&mut app);
    assert_eq!(tool, "write_knowledge");
    assert_eq!(args["title"], "Daily");
    assert_eq!(args["content"], "hello from file");

    let (mut app, _) = dispatch(
        "agent.layout.update",
        &[("file", &[layout_file.to_str().unwrap()])],
    );
    let (tool, args, _) = routed_tool(&mut app);
    assert_eq!(tool, "update_layout");
    assert_eq!(args, json!({ "tabs": [] }));

    let (mut app, _) = dispatch(
        "agent.terminal.run",
        &[("command", &["echo hi"]), ("timeout", &["45"])],
    );
    let mut query = app
        .world_mut()
        .query::<(&Name, &JsonArguments, &McpRequest)>();
    let (name, args, mcp) = query.single(app.world()).unwrap();
    assert_eq!(name.as_str(), "run");
    assert_eq!(args.0, json!({ "command": "echo hi" }));
    assert_eq!(mcp.run_block_timeout, Duration::from_secs(45));
}

#[test]
fn terminal_send_translates_tmux_keys_literal_hex_and_rejects_unknown_keys() {
    let (mut app, _) = dispatch(
        "agent.terminal.send",
        &[("text", &["echo hi", "Enter"]), ("terminal", &["term-1"])],
    );
    let (tool, args, _) = routed_tool(&mut app);
    assert_eq!(tool, "terminal_send");
    assert_eq!(args["text"], "echo hi\r");
    assert_eq!(args["raw_bytes"], json!(b"echo hi\r".to_vec()));
    assert_eq!(args["terminal"], "term-1");

    let (mut app, _) = dispatch(
        "agent.terminal.send",
        &[("text", &["C-c"]), ("literal", &["true"])],
    );
    assert_eq!(routed_tool(&mut app).1["text"], "C-c");

    let (mut app, _) = dispatch(
        "agent.terminal.send",
        &[("text", &["1b 5b 41", "0x03"]), ("hex", &["true"])],
    );
    assert_eq!(
        routed_tool(&mut app).1["raw_bytes"],
        json!(vec![0x1b, 0x5b, 0x41, 0x03])
    );

    let (app, invocation) = dispatch("agent.terminal.send", &[("text", &["C-invalid"])]);
    assert!(
        app.world()
            .get::<CliOutcome>(invocation)
            .unwrap()
            .0
            .is_err()
    );

    let (app, invocation) = dispatch(
        "agent.terminal.send",
        &[("text", &["C-invalid"]), ("json", &["true"])],
    );
    assert_eq!(
        app.world().get::<CliOutcome>(invocation).unwrap().0,
        Ok(1),
        "json mode must exit 1 with structured error"
    );
}

#[test]
fn terminal_read_forwards_capture_flags_and_validates_target_and_bounds() {
    let pid = vmux_api::protocol::ProcessId::new().to_string();
    let (mut app, _) = dispatch(
        "agent.terminal.read",
        &[
            ("target", &[&pid]),
            ("start", &["-50"]),
            ("end", &["-"]),
            ("escape_sequences", &["true"]),
            ("join_lines", &["true"]),
            ("alternate", &["true"]),
        ],
    );
    let (tool, args, _) = routed_tool(&mut app);
    assert_eq!(tool, "read_terminal");
    assert_eq!(args["target"], pid);
    assert_eq!(args["start_line"], -50);
    assert_eq!(args["end_line"], i32::MAX);
    assert_eq!(args["escape_sequences"], true);
    assert_eq!(args["join_lines"], true);
    assert_eq!(args["alternate_screen"], true);

    let (app, invocation) = dispatch("agent.terminal.read", &[("target", &["bad:target:extra"])]);
    assert!(
        app.world()
            .get::<CliOutcome>(invocation)
            .unwrap()
            .0
            .is_err()
    );

    let (app, invocation) = dispatch(
        "agent.terminal.read",
        &[("terminal", &[&pid]), ("start", &["notanint"])],
    );
    assert!(
        app.world()
            .get::<CliOutcome>(invocation)
            .unwrap()
            .0
            .is_err()
    );
}

#[test]
fn targeted_layout_space_and_terminal_commands_forward_target_directly_in_one_hop() {
    let (mut app, _) = dispatch("agent.layout.read", &[("target", &["Work:0.1"])]);
    let (tool, args, _) = routed_tool(&mut app);
    assert_eq!(tool, "read_layout");
    assert_eq!(args["target"], "Work:0.1");

    let (mut app, _) = dispatch("agent.layout.select_tab", &[("target", &["Work:logs"])]);
    let (tool, args, _) = routed_tool(&mut app);
    assert_eq!(tool, "select_tab");
    assert_eq!(args["target"], "Work:logs");

    let (mut app, _) = dispatch("agent.space.list", &[("target", &["Work"])]);
    let (tool, args, _) = routed_tool(&mut app);
    assert_eq!(tool, "list_spaces");
    assert_eq!(args["target"], "Work");

    let (mut app, _) = dispatch(
        "agent.space.rename",
        &[("target", &["Work"]), ("space_id", &["Office"])],
    );
    let (tool, args, _) = routed_tool(&mut app);
    assert_eq!(tool, "rename_space");
    assert_eq!(args["target"], "Work");
    assert_eq!(args["name"], "Office");

    let (mut app, _) = dispatch("agent.space.delete", &[("target", &["Work"])]);
    let (tool, args, _) = routed_tool(&mut app);
    assert_eq!(tool, "delete_space");
    assert_eq!(args["target"], "Work");

    let (mut app, _) = dispatch(
        "agent.terminal.run",
        &[("command", &["echo hi"]), ("target", &["Work:0.1"])],
    );
    let (tool, args, _) = routed_tool(&mut app);
    assert_eq!(tool, "run");
    assert_eq!(args["target"], "Work:0.1");

    let (mut app, _) = dispatch(
        "agent.terminal.send",
        &[("text", &["ls", "Enter"]), ("target", &["Work:0.1"])],
    );
    let (tool, args, _) = routed_tool(&mut app);
    assert_eq!(tool, "terminal_send");
    assert_eq!(args["target"], "Work:0.1");

    let (mut app, _) = dispatch(
        "agent.layout.open_page",
        &[
            ("url", &["https://example.com"]),
            ("tmux_target", &["Work:0.1"]),
        ],
    );
    let (tool, args, _) = routed_tool(&mut app);
    assert_eq!(tool, "open_page");
    assert_eq!(args["target"], "Work:0.1");
}

#[test]
fn layout_space_and_session_routes_fail_fast_on_invalid_targets_or_missing_args() {
    let (app, invocation) = dispatch("agent.layout.read", &[("target", &["work:.0"])]);
    assert!(
        app.world()
            .get::<CliOutcome>(invocation)
            .unwrap()
            .0
            .is_err()
    );

    let (app, invocation) = dispatch("agent.layout.select_tab", &[]);
    assert!(
        app.world()
            .get::<CliOutcome>(invocation)
            .unwrap()
            .0
            .is_err()
    );

    let (app, invocation) = dispatch("agent.space.delete", &[("target", &["a:b:c"])]);
    assert!(
        app.world()
            .get::<CliOutcome>(invocation)
            .unwrap()
            .0
            .is_err()
    );

    let (app, invocation) = dispatch("agent.session.kill", &[]);
    assert!(
        app.world()
            .get::<CliOutcome>(invocation)
            .unwrap()
            .0
            .is_err()
    );

    let (app, invocation) = dispatch(
        "agent.layout.open_page",
        &[
            ("url", &["https://example.com"]),
            ("target", &["tab"]),
            ("tmux_target", &["Work:0.0"]),
        ],
    );
    assert!(
        app.world()
            .get::<CliOutcome>(invocation)
            .unwrap()
            .0
            .is_err()
    );

    let (app, invocation) = dispatch(
        "agent.terminal.run",
        &[
            ("command", &["echo hi"]),
            ("terminal", &["term-1"]),
            ("target", &["Work:0.1"]),
        ],
    );
    assert!(
        app.world()
            .get::<CliOutcome>(invocation)
            .unwrap()
            .0
            .is_err()
    );
}
