use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Map, Value, json};
use vmux_api::protocol::ProcessId;
use vmux_ecs::cli::CliInvocation;

use super::format::CliFormat;
use crate::driver::CliIo;

pub(super) struct CliToolSpec {
    pub(super) tool: String,
    pub(super) arguments: Value,
    pub(super) format: CliFormat,
    pub(super) command_fallback: bool,
    pub(super) list_ui_commands: bool,
    pub(super) run_timeout: Option<Duration>,
    pub(super) host_shell: Option<String>,
    pub(super) out_path: Option<PathBuf>,
    pub(super) settings_path: Option<String>,
}

impl CliToolSpec {
    pub(super) fn handles(command: &str) -> bool {
        command.starts_with("agent.")
    }

    pub(super) fn resolve_anchor(invocation: &CliInvocation) -> Result<Option<ProcessId>, String> {
        let raw = invocation
            .value("anchor")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .or_else(|| CliIo::env_var("VMUX_ANCHOR"));
        match raw {
            Some(value) => value
                .parse::<ProcessId>()
                .map(Some)
                .map_err(|_| format!("invalid anchor process ID: {value}")),
            None => Ok(None),
        }
    }

    pub(super) fn from_invocation(invocation: &CliInvocation) -> Result<Self, String> {
        let command = invocation.command.as_str();
        if command.starts_with("agent.browser.") {
            return Self::browser(invocation);
        }
        if command.starts_with("agent.terminal.") {
            return Self::terminal(invocation);
        }
        if command.starts_with("agent.layout.") {
            return Self::layout(invocation);
        }
        if command.starts_with("agent.project.") {
            return Self::project(invocation);
        }
        if command.starts_with("agent.knowledge.") {
            return Self::knowledge(invocation);
        }
        if command.starts_with("agent.space.") {
            return Self::space(invocation);
        }
        if command.starts_with("agent.bookmark.") {
            return Self::bookmark(invocation);
        }
        if command.starts_with("agent.settings.") {
            return Self::settings(invocation);
        }
        if command.starts_with("agent.vault.") {
            return Self::vault(invocation);
        }
        if command == "agent.screenshot" || command.starts_with("agent.record.") {
            return Self::capture(invocation);
        }
        if command.starts_with("agent.simulator.") {
            return Self::simulator(invocation);
        }
        match command {
            "agent.ask" => Self::ask(invocation),
            "agent.ui" | "agent.ui.list" => Self::ui(invocation),
            "agent.notify" => Self::notify(invocation),
            "agent.profile.rename" => Self::profile(invocation),
            other => Err(format!("unsupported CLI command: {other}")),
        }
    }

    fn simple(tool: impl Into<String>, arguments: Value) -> Self {
        Self {
            tool: tool.into(),
            arguments,
            format: CliFormat::Plain,
            command_fallback: false,
            list_ui_commands: false,
            run_timeout: None,
            host_shell: None,
            out_path: None,
            settings_path: None,
        }
    }

    fn browser(invocation: &CliInvocation) -> Result<Self, String> {
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.browser.navigate" => {
                args.insert("url".into(), Self::required_str(invocation, "url")?.into());
                Self::insert_opt_str(&mut args, "pane", invocation.value("pane"));
                Ok(Self::simple("browser_navigate", Value::Object(args)))
            }
            "agent.browser.snapshot" => {
                Self::insert_opt_str(&mut args, "target", invocation.value("target"));
                Ok(Self::simple("browser_snapshot", Value::Object(args)))
            }
            "agent.browser.scroll" => {
                Self::insert_opt_str(&mut args, "to", invocation.value("to"));
                if let Some(delta) = invocation.value("delta") {
                    let parsed = delta
                        .parse::<i32>()
                        .map_err(|_| format!("invalid --delta value: {delta}"))?;
                    args.insert("delta".into(), json!(parsed));
                }
                Self::insert_opt_str(&mut args, "target", invocation.value("target"));
                Ok(Self::simple("browser_scroll", Value::Object(args)))
            }
            "agent.browser.back" => {
                Self::insert_opt_str(&mut args, "pane", invocation.value("pane"));
                Ok(Self::simple("browser_go_back", Value::Object(args)))
            }
            "agent.browser.forward" => {
                Self::insert_opt_str(&mut args, "pane", invocation.value("pane"));
                Ok(Self::simple("browser_go_forward", Value::Object(args)))
            }
            "agent.browser.history" => {
                args.insert(
                    "query".into(),
                    Self::required_str(invocation, "query")?.into(),
                );
                if let Some(limit) = Self::parse_opt_u64(invocation, "limit")? {
                    args.insert("limit".into(), json!(limit));
                }
                Ok(Self::simple("browser_history_search", Value::Object(args)))
            }
            "agent.browser.install_extension" => {
                args.insert(
                    "source".into(),
                    Self::required_str(invocation, "source")?.into(),
                );
                Ok(Self::simple(
                    "browser_install_extension",
                    Value::Object(args),
                ))
            }
            other => Err(format!("unknown browser subcommand: {other}")),
        }
    }

    fn terminal(invocation: &CliInvocation) -> Result<Self, String> {
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.terminal.run" => {
                args.insert(
                    "command".into(),
                    Self::required_str(invocation, "command")?.into(),
                );
                Self::insert_opt_str(&mut args, "shell", invocation.value("shell"));
                Self::insert_opt_str(&mut args, "terminal", invocation.value("terminal"));
                Self::insert_opt_str(&mut args, "mode", invocation.value("mode"));
                Self::insert_opt_str(&mut args, "direction", invocation.value("direction"));
                Self::insert_opt_str(&mut args, "beside", invocation.value("beside"));
                if invocation.flag("focus") {
                    args.insert("focus".into(), json!(true));
                }
                let timeout_secs = Self::parse_opt_u64(invocation, "timeout")?.unwrap_or(600);
                let mut spec = Self::simple("run", Value::Object(args));
                spec.format = CliFormat::Run;
                spec.run_timeout = Some(Duration::from_secs(timeout_secs));
                spec.host_shell = Some(CliIo::env_var("SHELL").unwrap_or_default());
                Ok(spec)
            }
            "agent.terminal.read" => {
                args.insert(
                    "terminal".into(),
                    Self::required_str(invocation, "terminal")?.into(),
                );
                Ok(Self::simple("read_terminal", Value::Object(args)))
            }
            "agent.terminal.send" => {
                args.insert(
                    "text".into(),
                    Self::required_str(invocation, "text")?.into(),
                );
                Self::insert_opt_str(&mut args, "terminal", invocation.value("terminal"));
                if invocation.flag("enter") {
                    args.insert("enter".into(), json!(true));
                }
                Ok(Self::simple("terminal_send", Value::Object(args)))
            }
            other => Err(format!("unknown terminal subcommand: {other}")),
        }
    }

    fn layout(invocation: &CliInvocation) -> Result<Self, String> {
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.layout.read" => Ok(Self::simple("read_layout", Value::Object(args))),
            "agent.layout.update" => {
                let raw = Self::read_text_source(invocation, "payload", "file")?;
                let parsed: Value = serde_json::from_str(&raw)
                    .map_err(|error| format!("invalid layout JSON: {error}"))?;
                Ok(Self::simple("update_layout", parsed))
            }
            "agent.layout.open_page" => Self::layout_open_page(invocation),
            "agent.layout.open_file" => {
                let raw = Self::required_str(invocation, "path")?;
                let path = CliIo::absolute_path(&raw)?;
                args.insert("path".into(), path.into());
                Self::insert_opt_str(&mut args, "direction", invocation.value("direction"));
                if invocation.flag("focus") {
                    args.insert("focus".into(), json!(true));
                }
                let mut spec = Self::simple("open_file", Value::Object(args));
                spec.run_timeout = Some(Duration::from_secs(30));
                Ok(spec)
            }
            "agent.layout.select_tab" => {
                let raw = Self::required_str(invocation, "index")?;
                let index = raw
                    .parse::<u8>()
                    .map_err(|_| format!("invalid tab index: {raw}"))?;
                args.insert("index".into(), json!(index));
                Ok(Self::simple("select_tab", Value::Object(args)))
            }
            other => Err(format!("unknown layout subcommand: {other}")),
        }
    }

    fn layout_open_page(invocation: &CliInvocation) -> Result<Self, String> {
        let mut args = Map::new();
        let target = invocation.value("target").unwrap_or("auto");
        let direction = invocation.value("direction");
        let focus = invocation.flag("focus");
        if target == "auto" {
            let url = invocation
                .value("url")
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or("URL is required when --in is auto")?;
            args.insert("url".into(), url.into());
            Self::insert_opt_str(&mut args, "direction", direction);
            if focus {
                args.insert("focus".into(), json!(true));
            }
            return Ok(Self::simple("open_page", Value::Object(args)));
        }
        if direction.is_some() || focus {
            return Err(format!(
                "--direction and --focus are only supported with --in auto (got --in {target})"
            ));
        }
        let command_id = match target {
            "place" => "open_in_place",
            "stack" => "open_in_new_stack",
            "tab" => "open_in_new_tab",
            "space" => "open_in_new_space",
            other => return Err(format!("unknown --in target: {other}")),
        };
        Self::insert_opt_str(&mut args, "url", invocation.value("url"));
        let mut spec = Self::simple(command_id, Value::Object(args));
        spec.command_fallback = true;
        Ok(spec)
    }

    fn project(invocation: &CliInvocation) -> Result<Self, String> {
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.project.select" => {
                Self::insert_opt_str(&mut args, "path", invocation.value("path"));
                Ok(Self::simple("select_project", Value::Object(args)))
            }
            "agent.project.worktree" => {
                Self::insert_opt_str(&mut args, "branch", invocation.value("branch"));
                Self::insert_opt_str(&mut args, "path", invocation.value("path"));
                Self::insert_opt_str(&mut args, "task", invocation.value("task"));
                if invocation.flag("create") {
                    args.insert("create".into(), json!(true));
                }
                Ok(Self::simple("create_worktree", Value::Object(args)))
            }
            other => Err(format!("unknown project subcommand: {other}")),
        }
    }

    fn ask(invocation: &CliInvocation) -> Result<Self, String> {
        let question = Self::required_str(invocation, "question")?;
        let options = invocation
            .values("options")
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();
        Ok(Self::simple(
            "request_user_choice",
            json!({
                "question": question,
                "options": options,
            }),
        ))
    }

    fn knowledge(invocation: &CliInvocation) -> Result<Self, String> {
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.knowledge.search" => {
                args.insert(
                    "query".into(),
                    Self::required_str(invocation, "query")?.into(),
                );
                if let Some(limit) = Self::parse_opt_u64(invocation, "limit")? {
                    args.insert("limit".into(), json!(limit));
                }
                Ok(Self::simple("search_knowledge", Value::Object(args)))
            }
            "agent.knowledge.read" => {
                args.insert(
                    "path".into(),
                    Self::required_str(invocation, "path")?.into(),
                );
                if let Some(line) = Self::parse_opt_u64(invocation, "line")? {
                    args.insert("line".into(), json!(line));
                }
                if let Some(limit) = Self::parse_opt_u64(invocation, "limit")? {
                    args.insert("limit".into(), json!(limit));
                }
                Ok(Self::simple("read_knowledge", Value::Object(args)))
            }
            "agent.knowledge.write" => {
                let title = Self::required_str(invocation, "title")?;
                let content = Self::read_text_source(invocation, "content", "file")?;
                args.insert("title".into(), title.into());
                args.insert("content".into(), content.into());
                Self::insert_opt_str(&mut args, "path", invocation.value("path"));
                Ok(Self::simple("write_knowledge", Value::Object(args)))
            }
            other => Err(format!("unknown knowledge subcommand: {other}")),
        }
    }

    fn space(invocation: &CliInvocation) -> Result<Self, String> {
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.space.list" => {
                let mut spec = Self::simple("list_spaces", Value::Object(args));
                spec.format = CliFormat::SpaceList;
                Ok(spec)
            }
            "agent.space.create" => {
                Self::insert_opt_str(&mut args, "name", invocation.value("name"));
                Ok(Self::simple("create_space", Value::Object(args)))
            }
            "agent.space.rename" => {
                args.insert(
                    "space_id".into(),
                    Self::required_str(invocation, "space_id")?.into(),
                );
                args.insert(
                    "name".into(),
                    Self::required_str(invocation, "name")?.into(),
                );
                Ok(Self::simple("rename_space", Value::Object(args)))
            }
            "agent.space.delete" => {
                args.insert(
                    "space_id".into(),
                    Self::required_str(invocation, "space_id")?.into(),
                );
                Ok(Self::simple("delete_space", Value::Object(args)))
            }
            other => Err(format!("unknown space subcommand: {other}")),
        }
    }

    fn bookmark(invocation: &CliInvocation) -> Result<Self, String> {
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.bookmark.list" => {
                let mut spec = Self::simple("bookmark_list", Value::Object(args));
                spec.format = CliFormat::BookmarkList;
                Ok(spec)
            }
            "agent.bookmark.add" => {
                args.insert("url".into(), Self::required_str(invocation, "url")?.into());
                Self::insert_opt_str(&mut args, "title", invocation.value("title"));
                Self::insert_opt_str(&mut args, "favicon_url", invocation.value("favicon_url"));
                Self::insert_opt_str(&mut args, "folder", invocation.value("folder"));
                Ok(Self::simple("bookmark_add", Value::Object(args)))
            }
            "agent.bookmark.remove" => {
                args.insert(
                    "uuid".into(),
                    Self::required_str(invocation, "uuid")?.into(),
                );
                Ok(Self::simple("bookmark_remove", Value::Object(args)))
            }
            "agent.bookmark.pin" => Self::bookmark_pin(invocation),
            "agent.bookmark.unpin" => {
                args.insert(
                    "uuid".into(),
                    Self::required_str(invocation, "uuid")?.into(),
                );
                Ok(Self::simple("bookmark_unpin", Value::Object(args)))
            }
            "agent.bookmark.folder_create" => {
                args.insert(
                    "name".into(),
                    Self::required_str(invocation, "name")?.into(),
                );
                Ok(Self::simple("bookmark_folder_create", Value::Object(args)))
            }
            other => Err(format!("unknown bookmark subcommand: {other}")),
        }
    }

    fn bookmark_pin(invocation: &CliInvocation) -> Result<Self, String> {
        let mut args = Map::new();
        let uuid = invocation.value("uuid");
        let url = invocation.value("url");
        let target = invocation.value("target");
        if uuid.is_some() && url.is_some() {
            return Err("bookmark pin accepts either --uuid or --url, not both".to_string());
        }
        if let Some(uuid) = uuid {
            args.insert("uuid".into(), uuid.into());
        } else if let Some(url) = url {
            args.insert("url".into(), url.into());
            Self::insert_opt_str(&mut args, "title", invocation.value("title"));
            Self::insert_opt_str(&mut args, "favicon_url", invocation.value("favicon_url"));
        } else if let Some(target) = target {
            if target.contains("://") {
                args.insert("url".into(), target.into());
                Self::insert_opt_str(&mut args, "title", invocation.value("title"));
                Self::insert_opt_str(&mut args, "favicon_url", invocation.value("favicon_url"));
            } else {
                args.insert("uuid".into(), target.into());
            }
        } else {
            return Err("bookmark pin requires a UUID or URL".to_string());
        }
        Ok(Self::simple("bookmark_pin", Value::Object(args)))
    }

    fn settings(invocation: &CliInvocation) -> Result<Self, String> {
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.settings.get" => {
                let mut spec = Self::simple("get_settings", Value::Object(args));
                spec.format = CliFormat::Settings;
                spec.settings_path = invocation
                    .value("path")
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string);
                Ok(spec)
            }
            "agent.settings.set" => {
                let path = Self::required_str(invocation, "path")?;
                let raw = Self::required_str(invocation, "value")?;
                let value = if invocation.flag("string") {
                    Value::String(raw)
                } else {
                    serde_json::from_str(&raw).unwrap_or(Value::String(raw))
                };
                args.insert("path".into(), path.into());
                args.insert("value".into(), value);
                Ok(Self::simple("update_settings", Value::Object(args)))
            }
            other => Err(format!("unknown settings subcommand: {other}")),
        }
    }

    fn vault(invocation: &CliInvocation) -> Result<Self, String> {
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.vault.status" => Ok(Self::simple("vault_status", Value::Object(args))),
            "agent.vault.open" => {
                Self::insert_opt_str(&mut args, "provider", invocation.value("provider"));
                Ok(Self::simple("open_vault", Value::Object(args)))
            }
            other => Err(format!("unknown vault subcommand: {other}")),
        }
    }

    fn capture(invocation: &CliInvocation) -> Result<Self, String> {
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.screenshot" => {
                Self::insert_opt_str(&mut args, "pane", invocation.value("pane"));
                let mut spec = Self::simple("screenshot", Value::Object(args));
                spec.out_path = invocation.value("out").map(PathBuf::from);
                Ok(spec)
            }
            "agent.record.start" => {
                Self::insert_opt_str(&mut args, "pane", invocation.value("pane"));
                if invocation.flag("gif") {
                    args.insert("gif".into(), json!(true));
                }
                if let Some(max_secs) = Self::parse_opt_u64(invocation, "max_secs")? {
                    args.insert("max_secs".into(), json!(max_secs));
                }
                Ok(Self::simple("record_start", Value::Object(args)))
            }
            "agent.record.stop" => {
                Self::insert_opt_str(&mut args, "dir", invocation.value("dir"));
                Self::insert_opt_str(&mut args, "name", invocation.value("name"));
                Ok(Self::simple("record_stop", Value::Object(args)))
            }
            other => Err(format!("unknown capture subcommand: {other}")),
        }
    }

    fn simulator(invocation: &CliInvocation) -> Result<Self, String> {
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.simulator.screenshot" => {
                let mut spec = Self::simple("simulator_screenshot", Value::Object(args));
                spec.out_path = invocation.value("out").map(PathBuf::from);
                Ok(spec)
            }
            "agent.simulator.tap" => {
                args.insert("x".into(), json!(Self::parse_u32(invocation, "x")?));
                args.insert("y".into(), json!(Self::parse_u32(invocation, "y")?));
                Ok(Self::simple("simulator_tap", Value::Object(args)))
            }
            "agent.simulator.swipe" => {
                args.insert(
                    "start_x".into(),
                    json!(Self::parse_u32(invocation, "start_x")?),
                );
                args.insert(
                    "start_y".into(),
                    json!(Self::parse_u32(invocation, "start_y")?),
                );
                args.insert("end_x".into(), json!(Self::parse_u32(invocation, "end_x")?));
                args.insert("end_y".into(), json!(Self::parse_u32(invocation, "end_y")?));
                if let Some(duration) = Self::parse_opt_u64(invocation, "duration_ms")? {
                    args.insert("duration_ms".into(), json!(duration));
                }
                Ok(Self::simple("simulator_swipe", Value::Object(args)))
            }
            "agent.simulator.type" => {
                args.insert(
                    "text".into(),
                    Self::required_str(invocation, "text")?.into(),
                );
                Ok(Self::simple("simulator_type", Value::Object(args)))
            }
            "agent.simulator.key" => {
                let raw = Self::required_str(invocation, "keycode")?;
                let keycode = raw
                    .parse::<u8>()
                    .map_err(|_| format!("invalid keycode (0-255): {raw}"))?;
                args.insert("keycode".into(), json!(keycode));
                Ok(Self::simple("simulator_key", Value::Object(args)))
            }
            "agent.simulator.button" => {
                args.insert(
                    "button".into(),
                    Self::required_str(invocation, "button")?.into(),
                );
                Ok(Self::simple("simulator_button", Value::Object(args)))
            }
            other => Err(format!("unknown simulator subcommand: {other}")),
        }
    }

    fn ui(invocation: &CliInvocation) -> Result<Self, String> {
        if invocation.command == "agent.ui.list" {
            let mut spec = Self::simple("ui_list", json!({}));
            spec.list_ui_commands = true;
            spec.format = CliFormat::UiList;
            return Ok(spec);
        }
        let command_id = invocation
            .value("command_id")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or("missing UI command ID; run `vmux ui list` to inspect available commands")?;
        let arguments = match invocation.value("args") {
            Some(raw) => serde_json::from_str::<Value>(raw)
                .map_err(|error| format!("invalid --args JSON: {error}"))?,
            None => json!({}),
        };
        let mut spec = Self::simple(command_id, arguments);
        spec.command_fallback = true;
        Ok(spec)
    }

    fn notify(invocation: &CliInvocation) -> Result<Self, String> {
        let mut args = Map::new();
        Self::insert_opt_str(&mut args, "title", invocation.value("title"));
        Self::insert_opt_str(&mut args, "body", invocation.value("body"));
        Ok(Self::simple("notify", Value::Object(args)))
    }

    fn profile(invocation: &CliInvocation) -> Result<Self, String> {
        let mut args = Map::new();
        args.insert(
            "name".into(),
            Self::required_str(invocation, "name")?.into(),
        );
        Ok(Self::simple("rename_profile", Value::Object(args)))
    }

    fn required_str(invocation: &CliInvocation, id: &str) -> Result<String, String> {
        invocation
            .value(id)
            .map(str::to_string)
            .ok_or_else(|| format!("missing required argument: {id}"))
    }

    fn insert_opt_str(map: &mut Map<String, Value>, key: &str, value: Option<&str>) {
        if let Some(value) = value {
            map.insert(key.into(), Value::String(value.to_string()));
        }
    }

    fn parse_opt_u64(invocation: &CliInvocation, id: &str) -> Result<Option<u64>, String> {
        match invocation.value(id) {
            Some(raw) => raw
                .parse::<u64>()
                .map(Some)
                .map_err(|_| format!("invalid --{id} value: {raw}")),
            None => Ok(None),
        }
    }

    fn parse_u32(invocation: &CliInvocation, id: &str) -> Result<u32, String> {
        let raw = Self::required_str(invocation, id)?;
        raw.parse::<u32>()
            .map_err(|_| format!("invalid {id} coordinate: {raw}"))
    }

    fn read_text_source(
        invocation: &CliInvocation,
        positional: &str,
        file_flag: &str,
    ) -> Result<String, String> {
        if let Some(path) = invocation.value(file_flag) {
            return CliIo::read_file(path);
        }
        if let Some(value) = invocation.value(positional)
            && value != "-"
        {
            return Ok(value.to_string());
        }
        CliIo::read_stdin()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::ffi::OsString;

    use super::*;

    fn invocation(command: &str, pairs: &[(&str, &[&str])]) -> CliInvocation {
        let mut arguments = BTreeMap::new();
        for (key, values) in pairs {
            arguments.insert(
                (*key).to_string(),
                values.iter().map(OsString::from).collect(),
            );
        }
        CliInvocation {
            command: command.to_string(),
            arguments,
        }
    }

    #[test]
    fn open_page_folds_container_variants_and_rejects_conflicting_flags() {
        let auto = CliToolSpec::from_invocation(&invocation(
            "agent.layout.open_page",
            &[
                ("url", &["https://example.com"]),
                ("target", &["auto"]),
                ("direction", &["right"]),
                ("focus", &["true"]),
            ],
        ))
        .unwrap();
        assert_eq!(auto.tool, "open_page");
        assert!(!auto.command_fallback);
        assert_eq!(auto.arguments["url"], "https://example.com");
        assert_eq!(auto.arguments["direction"], "right");
        assert_eq!(auto.arguments["focus"], true);

        for (target, expected) in [
            ("place", "open_in_place"),
            ("stack", "open_in_new_stack"),
            ("tab", "open_in_new_tab"),
            ("space", "open_in_new_space"),
        ] {
            let spec = CliToolSpec::from_invocation(&invocation(
                "agent.layout.open_page",
                &[("url", &["https://example.com"]), ("target", &[target])],
            ))
            .unwrap();
            assert_eq!(spec.tool, expected);
            assert!(spec.command_fallback);
        }

        assert!(
            CliToolSpec::from_invocation(&invocation(
                "agent.layout.open_page",
                &[("target", &["tab"]), ("direction", &["left"])],
            ))
            .is_err()
        );
    }

    #[test]
    fn ask_maps_question_and_multiple_options() {
        let spec = CliToolSpec::from_invocation(&invocation(
            "agent.ask",
            &[
                ("question", &["Pick one"]),
                ("options", &["First", "Second", "Third"]),
            ],
        ))
        .unwrap();
        assert_eq!(spec.tool, "request_user_choice");
        assert_eq!(spec.arguments["question"], "Pick one");
        assert_eq!(
            spec.arguments["options"],
            json!(["First", "Second", "Third"])
        );
    }

    #[test]
    fn settings_set_parses_json_or_falls_back_to_string() {
        let bool_spec = CliToolSpec::from_invocation(&invocation(
            "agent.settings.set",
            &[("path", &["auto_update"]), ("value", &["false"])],
        ))
        .unwrap();
        assert_eq!(bool_spec.arguments["value"], json!(false));

        let bare_str = CliToolSpec::from_invocation(&invocation(
            "agent.settings.set",
            &[("path", &["appearance.mode"]), ("value", &["dark"])],
        ))
        .unwrap();
        assert_eq!(bare_str.arguments["value"], json!("dark"));

        let forced_str = CliToolSpec::from_invocation(&invocation(
            "agent.settings.set",
            &[
                ("path", &["custom.code"]),
                ("value", &["123"]),
                ("string", &["true"]),
            ],
        ))
        .unwrap();
        assert_eq!(forced_str.arguments["value"], json!("123"));
    }

    #[test]
    fn bookmark_pin_accepts_uuid_or_url_positionally() {
        let by_url = CliToolSpec::from_invocation(&invocation(
            "agent.bookmark.pin",
            &[("target", &["https://vmux.ai"]), ("title", &["Vmux"])],
        ))
        .unwrap();
        assert_eq!(by_url.arguments["url"], "https://vmux.ai");
        assert_eq!(by_url.arguments["title"], "Vmux");

        let by_uuid = CliToolSpec::from_invocation(&invocation(
            "agent.bookmark.pin",
            &[("target", &["bm-123"])],
        ))
        .unwrap();
        assert_eq!(by_uuid.arguments["uuid"], "bm-123");
    }
}
