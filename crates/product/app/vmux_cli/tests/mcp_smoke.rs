use assert_cmd::Command;
use predicates::str::contains;

#[test]
fn mcp_initialize_returns_server_info() {
    let stdin = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-11-25\"}}\n";
    let mut cmd = Command::cargo_bin("vmux").unwrap();
    cmd.arg("mcp")
        .write_stdin(stdin)
        .assert()
        .success()
        .stdout(contains("\"name\":\"vmux\""))
        .stdout(contains("\"protocolVersion\":\"2025-11-25\""));
}

#[test]
fn mcp_tools_list_defaults_to_compact_progressive_disclosure() {
    let stdin = "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n";
    let mut cmd = Command::cargo_bin("vmux").unwrap();
    let assert = cmd
        .arg("mcp")
        .env_remove("VMUX_MCP_FULL_TOOLS")
        .write_stdin(stdin)
        .assert()
        .success();
    let output = String::from_utf8_lossy(&assert.get_output().stdout);
    assert!(output.contains("\"tools\""));
    assert!(output.contains("\"vmux_list_tools\""));
    assert!(output.contains("\"vmux_describe_tools\""));
    assert!(output.contains("\"vmux_call_tool\""));
    assert!(!output.contains("\"simulator_screenshot\""));
    assert!(!output.contains("\"bookmark_list\""));
    assert!(!output.contains("\"update_layout\""));
}

#[test]
fn mcp_compact_discovery_lists_and_describes_lazy_tools() {
    let stdin = concat!(
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"vmux_list_tools\",\"arguments\":{\"group\":\"simulator\"}}}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"vmux_describe_tools\",\"arguments\":{\"names\":[\"simulator_tap\"]}}}\n",
    );
    let mut cmd = Command::cargo_bin("vmux").unwrap();
    let assert = cmd
        .arg("mcp")
        .env_remove("VMUX_MCP_FULL_TOOLS")
        .write_stdin(stdin)
        .assert()
        .success();
    let output = String::from_utf8_lossy(&assert.get_output().stdout);
    assert!(output.contains("simulator_tap"));
    assert!(output.contains("inputSchema"));
}

#[test]
fn mcp_tools_list_full_mode_includes_layout_self_anchor_and_bookmark_tools() {
    let stdin = "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n";
    let mut cmd = Command::cargo_bin("vmux").unwrap();
    cmd.arg("mcp")
        .arg("--full-tools")
        .write_stdin(stdin)
        .assert()
        .success()
        .stdout(contains("\"read_layout\""))
        .stdout(contains("\"update_layout\""))
        .stdout(contains("\"open_page\""))
        .stdout(contains("\"run\""))
        .stdout(contains("\"bookmark_list\""))
        .stdout(contains("\"bookmark_add\""))
        .stdout(contains("\"bookmark_folder_create\""));
}

#[test]
fn mcp_tools_list_env_var_enables_full_mode() {
    let stdin = "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n";
    let mut cmd = Command::cargo_bin("vmux").unwrap();
    cmd.arg("mcp")
        .env("VMUX_MCP_FULL_TOOLS", "1")
        .write_stdin(stdin)
        .assert()
        .success()
        .stdout(contains("\"simulator_screenshot\""))
        .stdout(contains("\"bookmark_list\""));
}

#[test]
fn mcp_accepts_anchor_flag() {
    let stdin = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-11-25\"}}\n";
    let mut cmd = Command::cargo_bin("vmux").unwrap();
    cmd.arg("mcp")
        .arg("--anchor")
        .arg("00000000-0000-0000-0000-000000000000")
        .write_stdin(stdin)
        .assert()
        .success()
        .stdout(contains("\"name\":\"vmux\""));
}

#[test]
fn mcp_tools_list_excludes_legacy_layout_tools() {
    let stdin = "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/list\"}\n";
    let mut cmd = Command::cargo_bin("vmux").unwrap();
    let assert = cmd
        .arg("mcp")
        .arg("--full-tools")
        .write_stdin(stdin)
        .assert()
        .success();
    let out = assert.get_output().stdout.clone();
    let s = String::from_utf8_lossy(&out);
    for legacy in [
        "\"name\":\"split_v\"",
        "\"name\":\"split_h\"",
        "\"name\":\"close_pane\"",
        "\"name\":\"new_tab\"",
        "\"name\":\"tab_select_1\"",
        "\"name\":\"stack_new\"",
        "\"name\":\"get_state\"",
        "\"name\":\"list_tabs\"",
        "\"name\":\"list_terminals\"",
        "\"name\":\"read_file\"",
        "\"name\":\"grep\"",
        "\"name\":\"set_conversation_title\"",
    ] {
        assert!(!s.contains(legacy), "tool list still contains {legacy}");
    }
}
