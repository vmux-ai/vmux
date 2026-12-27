use std::path::{Path, PathBuf};

use bevy_ecs::prelude::Entity;
use vmux_command::CommandInvocation;

use crate::platform::{Host, WorkspacePlatform};
use crate::theme::ThemePreset;

use super::command_parse_tmux::TmuxPromptArgs;

pub(crate) const PROMPT_COMMANDS: &[&str] = &[
    "attach",
    "attach-session",
    "break-pane",
    "breakp",
    "capture-pane",
    "capturep",
    "cd",
    "choose-tree",
    "detach",
    "detach-client",
    "display-panes",
    "displayp",
    "find-window",
    "findw",
    "join-pane",
    "joinp",
    "kill-pane",
    "kill-session",
    "kill-space",
    "killp",
    "list-buffers",
    "list-keys",
    "lsb",
    "lsk",
    "move-pane",
    "movep",
    "new",
    "new-session",
    "new-space",
    "new-window",
    "neww",
    "next-layout",
    "nextl",
    "paste-buffer",
    "pasteb",
    "pipe-pane",
    "pipep",
    "proj",
    "project",
    "q",
    "quit",
    "rename",
    "rename-session",
    "rename-space",
    "rename-tab",
    "rename-window",
    "renamew",
    "respawn-pane",
    "respawnp",
    "select-layout",
    "selectl",
    "send",
    "send-keys",
    "set",
    "set-option",
    "set-window-option",
    "setw",
    "show",
    "show-options",
    "space",
    "split-window",
    "splitw",
    "swap-window",
    "swapw",
    "switch",
    "switch-client",
    "sync-panes",
    "synchronize-panes",
    "theme",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TuiPromptCommand {
    NewSpace {
        name: String,
        dir: Option<String>,
    },
    RenameSpace {
        name: String,
    },
    DeleteSpace {
        target: Option<String>,
    },
    SwitchSpace {
        target: String,
    },
    SynchronizePanes {
        state: Option<bool>,
    },
    RespawnPane {
        kill: bool,
    },
    ListKeys,
    SetOption {
        path: String,
        value: String,
    },
    ShowOptions {
        path: Option<String>,
    },
    CapturePane {
        print: bool,
    },
    SendKeys {
        keys: Vec<String>,
        literal: bool,
        hex: bool,
    },
    ListBuffers,
    PasteBuffer {
        index: Option<usize>,
    },
    ProjectAdd {
        path: String,
    },
    ProjectRemove {
        target: String,
    },
    ChangeDir {
        path: String,
    },
    InvokeCommand(&'static str),
    JoinPane {
        target: Option<String>,
        vertical: bool,
    },
    RenameTab {
        name: String,
    },
    PipePane {
        path: Option<String>,
    },
    FindWindow {
        query: Option<String>,
    },
    Theme(ThemePreset),
    Detach,
}

impl TryFrom<TuiPromptCommand> for CommandInvocation {
    type Error = ();

    fn try_from(command: TuiPromptCommand) -> Result<Self, Self::Error> {
        let (id, args) = match command {
            TuiPromptCommand::InvokeCommand(id) => (id, serde_json::json!({})),
            TuiPromptCommand::JoinPane { target, vertical } => (
                "join_pane",
                serde_json::json!({
                    "target_tab": target,
                    "direction": if vertical { "column" } else { "row" },
                }),
            ),
            TuiPromptCommand::RenameTab { name } => {
                ("rename_tab", serde_json::json!({ "name": name }))
            }
            TuiPromptCommand::PipePane { path } => {
                ("pipe_pane", serde_json::json!({ "path": path }))
            }
            TuiPromptCommand::FindWindow { query } => {
                ("find_window", serde_json::json!({ "query": query }))
            }
            _ => return Err(()),
        };
        Ok(Self::new(Entity::PLACEHOLDER, id).with_arguments(args))
    }
}

pub(crate) struct TuiPromptTokens<'a>(pub(crate) &'a str);

impl TuiPromptTokens<'_> {
    pub(crate) fn complete(self) -> Vec<String> {
        let trimmed = self.0.trim_start();
        if trimmed.is_empty() || trimmed.contains(char::is_whitespace) {
            return Vec::new();
        }
        let needle = trimmed.to_ascii_lowercase();
        PROMPT_COMMANDS
            .iter()
            .filter(|cmd| cmd.starts_with(&needle))
            .map(|cmd| (*cmd).to_string())
            .collect()
    }

    pub(crate) fn split(self) -> Vec<String> {
        let mut out = Vec::new();
        let mut cur = String::new();
        let mut quote: Option<char> = None;
        for ch in self.0.chars() {
            match quote {
                Some(q) if ch == q => quote = None,
                Some(_) => cur.push(ch),
                None if ch == '\'' || ch == '"' => quote = Some(ch),
                None if ch.is_whitespace() => {
                    if !cur.is_empty() {
                        out.push(std::mem::take(&mut cur));
                    }
                }
                None => cur.push(ch),
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
        out
    }

    pub(crate) fn parse_new(args: &[String]) -> TuiPromptCommand {
        let (mut name, mut dir, mut idx) = (String::new(), None, 0usize);
        while idx < args.len() {
            match args[idx].as_str() {
                "-s" if idx + 1 < args.len() => {
                    name = args[idx + 1].clone();
                    idx += 2;
                }
                "-c" if idx + 1 < args.len() => {
                    dir = Some(args[idx + 1].clone());
                    idx += 2;
                }
                flag if flag.starts_with('-') => idx += 1,
                pos => {
                    if name.is_empty() {
                        name = pos.to_owned();
                    } else if dir.is_none() {
                        dir = Some(pos.to_owned());
                    }
                    idx += 1;
                }
            }
        }
        TuiPromptCommand::NewSpace { name, dir }
    }

    pub(crate) fn flag_value(args: &[String], flag: &str) -> Option<String> {
        args.windows(2)
            .find(|pair| pair[0] == flag)
            .map(|pair| pair[1].clone())
    }

    pub(crate) fn reject_target(args: &[String], cmd: &str) -> Result<(), String> {
        if args.iter().any(|arg| arg == "-t") {
            return Err(format!(":{cmd} does not support explicit -t targets"));
        }
        Ok(())
    }

    pub(crate) fn positional(args: &[String], value_flags: &[&str]) -> Vec<String> {
        let mut out = Vec::new();
        let mut idx = 0usize;
        while idx < args.len() {
            let arg = args[idx].as_str();
            if value_flags.contains(&arg) {
                idx += 2;
            } else if arg.starts_with('-') && arg.len() > 1 {
                idx += 1;
            } else {
                out.push(args[idx].clone());
                idx += 1;
            }
        }
        out
    }
}

pub(crate) struct TuiPromptParser<'a>(pub(crate) &'a str);

impl TuiPromptParser<'_> {
    pub(crate) fn parse(self) -> Result<Option<TuiPromptCommand>, String> {
        let trimmed = self.0.trim().trim_start_matches(':').trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let tokens = TuiPromptTokens(trimmed).split();
        let Some((cmd, args)) = tokens.split_first() else {
            return Ok(None);
        };
        if let Some(parsed) = Self::parse_core(cmd, args)? {
            return Ok(Some(parsed));
        }
        TmuxPromptArgs(args).parse(cmd).map(Some)
    }

    fn parse_core(cmd: &str, args: &[String]) -> Result<Option<TuiPromptCommand>, String> {
        let target =
            |flag: &str| TuiPromptTokens::flag_value(args, flag).or_else(|| args.first().cloned());
        let parsed = match cmd {
            "new" | "new-session" | "new-space" => TuiPromptTokens::parse_new(args),
            "rename" | "rename-session" | "rename-space" => {
                let name = args.join(" ");
                if name.trim().is_empty() {
                    return Err("Usage: :rename <name>".into());
                }
                TuiPromptCommand::RenameSpace { name }
            }
            "kill-session" | "kill-space" => TuiPromptCommand::DeleteSpace {
                target: target("-t"),
            },
            "switch" | "switch-client" | "attach" | "attach-session" | "space" => {
                match target("-t") {
                    Some(t) if !t.is_empty() => TuiPromptCommand::SwitchSpace { target: t },
                    _ => return Err("Usage: :switch <space>".into()),
                }
            }
            "project" | "proj" => Self::parse_project(args)?,
            "cd" => match args.first().filter(|p| !p.is_empty()) {
                Some(path) => TuiPromptCommand::ChangeDir { path: path.clone() },
                None => return Err("Usage: :cd <dir>".into()),
            },
            "split-window" | "splitw" => {
                let id = if args.iter().any(|a| a == "-v") {
                    "open_in_pane_bottom"
                } else {
                    "open_in_pane_right"
                };
                TuiPromptCommand::InvokeCommand(id)
            }
            "new-window" | "neww" => TuiPromptCommand::InvokeCommand("open_in_new_tab"),
            "kill-pane" | "killp" => TuiPromptCommand::InvokeCommand("close_pane"),
            "choose-buffer" => TuiPromptCommand::InvokeCommand("choose_buffer"),
            "theme" => {
                let preset = args
                    .first()
                    .and_then(|n| ThemePreset::parse(n))
                    .ok_or_else(|| "Unknown theme preset".to_string())?;
                TuiPromptCommand::Theme(preset)
            }
            "detach" | "detach-client" | "q" | "quit" => TuiPromptCommand::Detach,
            _ => return Ok(None),
        };
        Ok(Some(parsed))
    }

    fn parse_project(args: &[String]) -> Result<TuiPromptCommand, String> {
        match args {
            [sub, rest @ ..] if matches!(sub.as_str(), "add" | "open" | "use") => {
                let path = rest.join(" ");
                (!path.trim().is_empty())
                    .then_some(TuiPromptCommand::ProjectAdd { path })
                    .ok_or_else(|| "Usage: :project add <path>".into())
            }
            [sub, rest @ ..] if matches!(sub.as_str(), "rm" | "remove" | "del" | "forget") => {
                let target = rest.join(" ");
                (!target.trim().is_empty())
                    .then_some(TuiPromptCommand::ProjectRemove { target })
                    .ok_or_else(|| "Usage: :project rm <name-or-path>".into())
            }
            [single] => Ok(TuiPromptCommand::ProjectAdd {
                path: single.clone(),
            }),
            _ => Err("Usage: :project [add|rm] <path>".into()),
        }
    }
}

pub(crate) struct PromptPathResolver<'a>(pub(crate) &'a Path);

impl PromptPathResolver<'_> {
    pub(crate) fn expand(&self, raw: &str) -> PathBuf {
        let trimmed = raw.trim();
        let home = Host::home_dir();
        if trimmed == "~" {
            return home;
        }
        if let Some(rest) = trimmed.strip_prefix("~/") {
            return home.join(rest);
        }
        let path = PathBuf::from(trimmed);
        if path.is_absolute() {
            return path;
        }
        let candidate = self.0.join(&path);
        if candidate.is_dir() {
            return candidate;
        }
        let under_projects = home.join(".vmux/projects").join(&path);
        if under_projects.is_dir() {
            return under_projects;
        }
        candidate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tmux_and_space_project_commands() {
        assert_eq!(
            TuiPromptParser("new-session -s mistral -c ~/dashboard").parse(),
            Ok(Some(TuiPromptCommand::NewSpace {
                name: "mistral".into(),
                dir: Some("~/dashboard".into()),
            }))
        );
        assert_eq!(
            TuiPromptParser("rename-window dev").parse(),
            Ok(Some(TuiPromptCommand::RenameTab { name: "dev".into() }))
        );
        assert_eq!(
            TuiPromptParser("breakp").parse(),
            Ok(Some(TuiPromptCommand::InvokeCommand("break_pane")))
        );
        assert_eq!(
            TuiPromptParser("join-pane -v -s 1").parse(),
            Ok(Some(TuiPromptCommand::JoinPane {
                target: Some("1".into()),
                vertical: true,
            }))
        );
        assert_eq!(
            TuiPromptParser("selectl tiled").parse(),
            Ok(Some(TuiPromptCommand::InvokeCommand("layout_tiled")))
        );
        assert_eq!(
            TuiPromptParser("select-layout").parse(),
            Ok(Some(TuiPromptCommand::InvokeCommand("next_layout")))
        );
        assert!(
            TuiPromptParser("select-layout invalid-preset")
                .parse()
                .is_err()
        );
        assert_eq!(
            TuiPromptParser("nextl").parse(),
            Ok(Some(TuiPromptCommand::InvokeCommand("next_layout")))
        );
        assert_eq!(
            TuiPromptParser("sync-panes on").parse(),
            Ok(Some(TuiPromptCommand::SynchronizePanes {
                state: Some(true),
            }))
        );
        assert_eq!(
            TuiPromptParser("setw synchronize-panes").parse(),
            Ok(Some(TuiPromptCommand::SynchronizePanes { state: None }))
        );
        assert_eq!(
            TuiPromptParser("respawnp -k").parse(),
            Ok(Some(TuiPromptCommand::RespawnPane { kill: true }))
        );
        assert_eq!(
            TuiPromptParser("pipep /tmp/out.log").parse(),
            Ok(Some(TuiPromptCommand::PipePane {
                path: Some("/tmp/out.log".into()),
            }))
        );
        assert_eq!(
            TuiPromptParser("lsk").parse(),
            Ok(Some(TuiPromptCommand::ListKeys))
        );
        assert_eq!(
            TuiPromptParser("set -g layout.pane.gap 8").parse(),
            Ok(Some(TuiPromptCommand::SetOption {
                path: "layout.pane.gap".into(),
                value: "8".into(),
            }))
        );
        assert_eq!(
            TuiPromptParser("show-options layout.pane.gap").parse(),
            Ok(Some(TuiPromptCommand::ShowOptions {
                path: Some("layout.pane.gap".into()),
            }))
        );
        assert_eq!(
            TuiPromptParser("capturep -p").parse(),
            Ok(Some(TuiPromptCommand::CapturePane { print: true }))
        );
        assert_eq!(
            TuiPromptParser("send-keys -l echo C-c").parse(),
            Ok(Some(TuiPromptCommand::SendKeys {
                keys: vec!["echo".into(), "C-c".into()],
                literal: true,
                hex: false,
            }))
        );
        assert_eq!(
            TuiPromptParser("lsb").parse(),
            Ok(Some(TuiPromptCommand::ListBuffers))
        );
        assert_eq!(
            TuiPromptParser("pasteb -b buffer2").parse(),
            Ok(Some(TuiPromptCommand::PasteBuffer { index: Some(2) }))
        );
        assert!(
            TuiPromptTokens("ren")
                .complete()
                .contains(&"rename-window".to_string())
        );
        assert!(
            TuiPromptTokens("set")
                .complete()
                .contains(&"set-option".to_string())
        );
        assert_eq!(
            TuiPromptParser("break-pane").parse(),
            Ok(Some(TuiPromptCommand::InvokeCommand("break_pane")))
        );
        assert_eq!(
            TuiPromptParser("join-pane -v -t 2").parse(),
            Ok(Some(TuiPromptCommand::JoinPane {
                target: Some("2".into()),
                vertical: true,
            }))
        );
        assert_eq!(
            TuiPromptParser("select-layout tiled").parse(),
            Ok(Some(TuiPromptCommand::InvokeCommand("layout_tiled")))
        );
        assert_eq!(
            TuiPromptParser("respawn-pane").parse(),
            Ok(Some(TuiPromptCommand::RespawnPane { kill: false }))
        );
        assert_eq!(
            TuiPromptParser("pipe-pane /tmp/out.log").parse(),
            Ok(Some(TuiPromptCommand::PipePane {
                path: Some("/tmp/out.log".into()),
            }))
        );
        assert_eq!(
            TuiPromptParser("rename-window build").parse(),
            Ok(Some(TuiPromptCommand::RenameTab {
                name: "build".into(),
            }))
        );
        assert_eq!(
            TuiPromptParser("choose-tree").parse(),
            Ok(Some(TuiPromptCommand::InvokeCommand("choose_tree")))
        );
        assert_eq!(
            TuiPromptParser("find-window api").parse(),
            Ok(Some(TuiPromptCommand::FindWindow {
                query: Some("api".into()),
            }))
        );
        for rejected in [
            "send-keys -t B C-c",
            "rename-window -t 1 dev",
            "select-layout -t 1 tiled",
            "pipe-pane -t 1 /tmp/out.log",
            "set -t 1 layout.pane.gap 8",
            "show-options -t 1 layout.pane.gap",
            "respawn-pane -t 1 -k",
            "capture-pane -t 1 -p",
        ] {
            assert!(
                TuiPromptParser(rejected).parse().is_err(),
                "must reject explicit -t in {rejected:?}"
            );
        }
        assert_eq!(
            TuiPromptParser("send-keys -- -t").parse(),
            Ok(Some(TuiPromptCommand::SendKeys {
                keys: vec!["-t".into()],
                literal: false,
                hex: false,
            }))
        );
    }
}
