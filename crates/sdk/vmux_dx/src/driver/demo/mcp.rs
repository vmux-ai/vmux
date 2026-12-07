use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{Value, json};

use crate::Result;
use crate::demo::spec::{DemoSpec, PaneSpec, StepSpec};
use crate::demo::stage::{
    build_add_tab_payload, build_beside_payload, find_terminal, format_tpl, is_loading, make_pane,
};

pub(crate) struct DemoMcp {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl DemoMcp {
    pub(crate) fn connect(
        cli_bin: &Path,
        profile: &str,
        env_map: &BTreeMap<String, String>,
    ) -> Result<Self> {
        let mut cmd = Command::new(cli_bin);
        cmd.args(["mcp", "--full-tools", "--profile", profile])
            .envs(env_map)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = cmd.spawn()?;
        let stdin = child.stdin.take().ok_or("failed to open vmux mcp stdin")?;
        let stdout = child
            .stdout
            .take()
            .ok_or("failed to open vmux mcp stdout")?;
        let mut client = Self {
            child,
            stdin,
            stdout: BufReader::new(stdout),
            next_id: 1,
        };
        let _ = client.rpc(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "vmux-dx-demo", "version": "1" }
            }),
        )?;
        Ok(client)
    }

    pub(crate) fn rpc(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let line = serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        }))?;
        writeln!(self.stdin, "{line}")?;
        self.stdin.flush()?;
        let mut response = String::new();
        let read = self.stdout.read_line(&mut response)?;
        if read == 0 {
            return Err("vmux mcp closed stdout".into());
        }
        Ok(serde_json::from_str(&response)?)
    }

    pub(crate) fn call(&mut self, name: &str, arguments: Value) -> Result<(bool, String)> {
        let resp = self.rpc(
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )?;
        let result = resp.get("result").cloned().unwrap_or(Value::Null);
        let is_err = result
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut text = String::new();
        if let Some(items) = result.get("content").and_then(Value::as_array) {
            for item in items {
                if item.get("type").and_then(Value::as_str) == Some("text")
                    && let Some(chunk) = item.get("text").and_then(Value::as_str)
                {
                    text.push_str(chunk);
                }
            }
        }
        if is_err && name != "read_layout" {
            let preview: String = text.chars().take(200).collect();
            eprintln!("  [warn] {name}: {preview}");
        }
        Ok((is_err, text))
    }

    pub(crate) fn screenshot_bytes(&mut self) -> Result<Vec<u8>> {
        let resp = self.rpc(
            "tools/call",
            json!({ "name": "screenshot", "arguments": {} }),
        )?;
        let result = resp.get("result").ok_or("missing screenshot result")?;
        if result
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            return Err(format!("screenshot failed: {result}").into());
        }
        let items = result
            .get("content")
            .and_then(Value::as_array)
            .ok_or("screenshot missing content array")?;
        for item in items {
            if item.get("type").and_then(Value::as_str) == Some("image")
                && let Some(data) = item.get("data").and_then(Value::as_str)
            {
                return Ok(base64::engine::general_purpose::STANDARD.decode(data)?);
            }
        }
        Err("screenshot returned no image content".into())
    }

    pub(crate) fn wait_settled(&mut self, timeout_sec: f64) -> Option<Value> {
        let deadline = Instant::now() + Duration::from_secs_f64(timeout_sec);
        while Instant::now() < deadline {
            if let Ok((false, text)) = self.call("read_layout", json!({}))
                && let Ok(snap) = serde_json::from_str::<Value>(&text)
                && let Some(tabs) = snap.get("tabs").and_then(Value::as_array)
            {
                let active = tabs
                    .iter()
                    .find(|tab| tab.get("is_active").and_then(Value::as_bool) == Some(true))
                    .or_else(|| tabs.last());
                if let Some(root) = active.and_then(|tab| tab.get("root"))
                    && !is_loading(root)
                {
                    return Some(snap);
                }
            }
            thread::sleep(Duration::from_millis(400));
        }
        None
    }

    pub(crate) fn open_internal_url(&mut self, url: &str, kind: &str) -> Result<()> {
        let (err, _) = self.call("open_in_new_stack", json!({ "url": url }))?;
        if !err {
            return Ok(());
        }
        let (rerr, txt) = self.call("read_layout", json!({}))?;
        if rerr {
            return Ok(());
        }
        let snap: Value = serde_json::from_str(&txt)?;
        let mut tabs = snap
            .get("tabs")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if let Some(active) = tabs
            .iter_mut()
            .find(|tab| tab.get("is_active").and_then(Value::as_bool) == Some(true))
        {
            active["root"] = make_pane(url, kind);
            let _ = self.call("update_layout", json!({ "tabs": tabs }))?;
        }
        Ok(())
    }

    pub(crate) fn stage_add_tab(
        &mut self,
        step: &StepSpec,
        repo: &Path,
        docker_sock: &str,
    ) -> Result<()> {
        let (err, txt) = self.call("read_layout", json!({}))?;
        if err {
            return Ok(());
        }
        let snap: Value = serde_json::from_str(&txt)?;
        if let Some(payload) = build_add_tab_payload(&snap, step, repo, docker_sock) {
            let _ = self.call("update_layout", payload)?;
        }
        Ok(())
    }

    pub(crate) fn stage_beside(
        &mut self,
        right_specs: &[PaneSpec],
        weights: Option<&[f64]>,
        col_weights: Option<&[f64]>,
        preserve_terminal: bool,
        repo: &Path,
        docker_sock: &str,
    ) -> Result<()> {
        for _ in 0..4 {
            if let Ok((false, txt)) = self.call("read_layout", json!({}))
                && let Ok(snap) = serde_json::from_str::<Value>(&txt)
                && let Some(payload) = build_beside_payload(
                    &snap,
                    right_specs,
                    weights,
                    col_weights,
                    preserve_terminal,
                    repo,
                    docker_sock,
                )
            {
                let (uerr, _) = self.call("update_layout", payload)?;
                if !uerr {
                    return Ok(());
                }
            }
            thread::sleep(Duration::from_millis(600));
        }
        Err("stage_beside failed after retries".into())
    }

    pub(crate) fn run_in_active_terminal(&mut self, command: &str) -> Result<()> {
        let mut found_term: Option<(Value, Option<String>, Value)> = None;
        for _ in 0..16 {
            if let Ok((false, txt)) = self.call("read_layout", json!({}))
                && let Ok(snap) = serde_json::from_str::<Value>(&txt)
                && let Some(tabs) = snap.get("tabs").and_then(Value::as_array)
            {
                let active = tabs
                    .iter()
                    .find(|tab| tab.get("is_active").and_then(Value::as_bool) == Some(true))
                    .or_else(|| tabs.last());
                if let Some(root) = active.and_then(|tab| tab.get("root"))
                    && let Some((term_pane, pid)) = find_terminal(root)
                {
                    let ready = pid.is_some();
                    found_term = Some((term_pane, pid, snap));
                    if ready {
                        break;
                    }
                }
            }
            thread::sleep(Duration::from_millis(400));
        }
        let Some((term_pane, pid, snap)) = found_term else {
            let (_, diag) = self.call("read_layout", json!({})).unwrap_or_default();
            return Err(format!("no terminal pane found in active tab: {diag}").into());
        };
        let saved_focused = snap["focused"].clone();
        if pid.is_none()
            && let (Some(pid_str), Some(sid_str)) = (
                term_pane.get("id").and_then(Value::as_str),
                term_pane.pointer("/stacks/0/id").and_then(Value::as_str),
            )
        {
            let mut focused = saved_focused.clone();
            focused["pane"] = json!(pid_str);
            focused["stack"] = json!(sid_str);
            let _ = self.call(
                "update_layout",
                json!({ "tabs": snap["tabs"], "focused": focused }),
            );
        }
        thread::sleep(Duration::from_millis(1800));
        let send_args = match pid.as_deref() {
            Some(id) => json!({ "terminal": id, "text": command, "enter": true }),
            None => json!({ "text": command, "enter": true }),
        };
        let (serr, stxt) = self.call("terminal_send", send_args)?;
        if serr {
            return Err(format!("terminal_send failed: {stxt}").into());
        }
        if let Some(id) = pid.as_deref() {
            let deadline = Instant::now() + Duration::from_secs(14);
            while Instant::now() < deadline {
                if let Ok((false, output)) = self.call("read_terminal", json!({ "terminal": id }))
                    && output.lines().count() >= 3
                {
                    break;
                }
                thread::sleep(Duration::from_millis(400));
            }
        } else {
            thread::sleep(Duration::from_millis(1200));
            let _ = self.call(
                "update_layout",
                json!({ "tabs": snap["tabs"], "focused": saved_focused }),
            );
        }
        Ok(())
    }

    pub(crate) fn start_agent_session(
        &mut self,
        agent: &str,
        prompt: &str,
        cwd: Option<&Path>,
        max_wait_sec: f64,
    ) -> Result<()> {
        let mut args = json!({ "agent": agent, "prompt": prompt });
        if let Some(dir) = cwd {
            args["cwd"] = json!(dir.display().to_string());
        }
        let (err, txt) = self.call("start_session", args)?;
        if err {
            return Err(format!("start_session failed for {agent}: {txt}").into());
        }
        let parsed: Value = serde_json::from_str(&txt)?;
        let sid = parsed
            .get("sid")
            .and_then(Value::as_str)
            .ok_or("start_session missing sid")?;
        let deadline = Instant::now() + Duration::from_secs_f64(max_wait_sec);
        let mut last_status = String::new();
        let mut got_reply = false;
        while Instant::now() < deadline {
            if let Ok((false, stxt)) = self.call("session_status", json!({ "sid": sid }))
                && let Ok(status) = serde_json::from_str::<Value>(&stxt)
            {
                last_status = stxt;
                if let Some(error) = status.get("error").and_then(Value::as_str) {
                    return Err(format!("agent {agent} session error: {error}").into());
                }
                let replies = status
                    .get("assistant_messages")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                if replies > 0 {
                    got_reply = true;
                }
                let state = status.get("state").and_then(Value::as_str).unwrap_or("");
                if replies > 0 && state == "idle" {
                    println!("  [agent] {agent} completed reply cleanly");
                    return Ok(());
                }
            }
            thread::sleep(Duration::from_millis(700));
        }
        if got_reply {
            println!("  [agent] {agent} produced reply cleanly");
            return Ok(());
        }
        Err(format!("agent {agent} timed out after {max_wait_sec}s (last={last_status})").into())
    }

    pub(crate) fn execute_step(
        &mut self,
        demo: &DemoSpec,
        step: &StepSpec,
        root: &Path,
        docker_sock: &str,
        internal_scheme: &str,
    ) -> Result<()> {
        let hold = Duration::from_secs_f64(if step.hold_sec > 0.0 {
            step.hold_sec
        } else {
            2.8
        });
        match step.action.as_str() {
            "hold" => thread::sleep(hold),
            "navigate" => {
                let url = format_tpl(step.url.as_deref().unwrap_or(""), root, docker_sock);
                if url.starts_with(internal_scheme) {
                    let kind = step.kind.as_deref().unwrap_or_else(|| {
                        url.trim_start_matches(internal_scheme)
                            .split('/')
                            .next()
                            .unwrap_or("browser")
                    });
                    self.open_internal_url(&url, kind)?;
                } else {
                    let _ = self.call("browser_navigate", json!({ "url": url }))?;
                }
                let _ = self.wait_settled(14.0);
                thread::sleep(hold);
            }
            "create_space" => {
                thread::sleep(Duration::from_secs(1));
                let name = step.space_name.as_deref().unwrap_or("Workspace");
                let _ = self.call("create_space", json!({ "name": name }))?;
                let _ = self.wait_settled(12.0);
                if let Some(url) = step.url.as_deref() {
                    let _ = self.call(
                        "browser_navigate",
                        json!({ "url": format_tpl(url, root, docker_sock) }),
                    )?;
                    let _ = self.wait_settled(12.0);
                }
                thread::sleep(hold);
            }
            "add_tab" => {
                self.stage_add_tab(step, root, docker_sock)?;
                let _ = self.wait_settled(10.0);
                thread::sleep(hold);
            }
            "open_in_new_stack" => {
                let url = format_tpl(step.url.as_deref().unwrap_or(""), root, docker_sock);
                let _ = self.call("open_in_new_stack", json!({ "url": url }))?;
                let _ = self.wait_settled(12.0);
                thread::sleep(hold);
            }
            "start_session" => {
                let agent = demo
                    .agent
                    .as_deref()
                    .ok_or("start_session step requires demo.agent")?;
                let prompt = step
                    .prompt
                    .as_deref()
                    .ok_or("start_session step requires prompt")?;
                let cwd = demo.use_repo_cwd.then_some(root);
                let max_wait = if step.max_wait_sec > 0.0 {
                    step.max_wait_sec
                } else {
                    35.0
                };
                self.start_agent_session(agent, prompt, cwd, max_wait)?;
                thread::sleep(hold);
            }
            "split_beside" => {
                let weights = (!step.weights.is_empty()).then_some(step.weights.as_slice());
                let col_weights =
                    (!step.column_weights.is_empty()).then_some(step.column_weights.as_slice());
                let has_external_web = step.panes.iter().any(|pane| {
                    pane.url.starts_with("http://") || pane.url.starts_with("https://")
                });
                self.stage_beside(
                    &step.panes,
                    weights,
                    col_weights,
                    step.preserve_terminal,
                    root,
                    docker_sock,
                )?;
                if has_external_web {
                    thread::sleep(Duration::from_millis(2200));
                    let _ = self.wait_settled(18.0);
                    thread::sleep(Duration::from_millis(2200));
                } else {
                    let _ = self.wait_settled(12.0);
                }
                if let Some(cmd) = step.terminal_command.as_deref() {
                    self.run_in_active_terminal(&format_tpl(cmd, root, docker_sock))?;
                }
                thread::sleep(hold);
            }
            other => return Err(format!("unknown demo step action '{other}'").into()),
        }
        Ok(())
    }
}

impl Drop for DemoMcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
