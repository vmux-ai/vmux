use std::path::{Path, PathBuf};

use bevy::prelude::Entity;
use vmux_command::CommandInvocation;

use crate::driver::io::TuiFs;
use crate::theme::ThemePreset;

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

impl TuiPromptCommand {
    pub(super) fn into_invocation(self) -> Option<CommandInvocation> {
        let (id, args) = match self {
            Self::InvokeCommand(id) => (id, serde_json::json!({})),
            Self::JoinPane { target, vertical } => (
                "join_pane",
                serde_json::json!({
                    "target_tab": target,
                    "direction": if vertical { "column" } else { "row" },
                }),
            ),
            Self::RenameTab { name } => ("rename_tab", serde_json::json!({ "name": name })),
            Self::PipePane { path } => ("pipe_pane", serde_json::json!({ "path": path })),
            Self::FindWindow { query } => ("find_window", serde_json::json!({ "query": query })),
            _ => return None,
        };
        Some(CommandInvocation::new(Entity::PLACEHOLDER, id).with_arguments(args))
    }
}

pub(crate) struct TuiPromptTokens<'a>(pub(crate) &'a str);

impl TuiPromptTokens<'_> {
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
        let target =
            |flag: &str| TuiPromptTokens::flag_value(args, flag).or_else(|| args.first().cloned());
        match cmd.as_str() {
            "new" | "new-session" | "new-space" => Ok(Some(TuiPromptTokens::parse_new(args))),
            "rename" | "rename-session" | "rename-space" => {
                let name = args.join(" ");
                if name.trim().is_empty() {
                    return Err("Usage: :rename <name>".into());
                }
                Ok(Some(TuiPromptCommand::RenameSpace { name }))
            }
            "kill-session" | "kill-space" => Ok(Some(TuiPromptCommand::DeleteSpace {
                target: target("-t"),
            })),
            "switch" | "switch-client" | "attach" | "attach-session" | "space" => {
                match target("-t") {
                    Some(t) if !t.is_empty() => {
                        Ok(Some(TuiPromptCommand::SwitchSpace { target: t }))
                    }
                    _ => Err("Usage: :switch <space>".into()),
                }
            }
            "project" | "proj" => Self::parse_project(args).map(Some),
            "cd" => match args.first().filter(|p| !p.is_empty()) {
                Some(path) => Ok(Some(TuiPromptCommand::ChangeDir { path: path.clone() })),
                None => Err("Usage: :cd <dir>".into()),
            },
            "split-window" | "splitw" | "new-window" | "neww" | "kill-pane" | "killp"
            | "break-pane" | "breakp" | "join-pane" | "joinp" | "move-pane" | "movep"
            | "next-layout" | "nextl" | "select-layout" | "selectl" | "display-panes"
            | "displayp" | "synchronize-panes" | "sync-panes" | "setw" | "set-window-option"
            | "respawn-pane" | "respawnp" | "pipe-pane" | "pipep" | "rename-window" | "renamew"
            | "rename-tab" | "swap-window" | "swapw" | "choose-tree" | "find-window" | "findw" => {
                TmuxPromptParser(cmd).parse(args, target).map(Some)
            }
            "theme" => args
                .first()
                .and_then(|n| ThemePreset::parse(n))
                .map(|p| Some(TuiPromptCommand::Theme(p)))
                .ok_or_else(|| "Unknown theme preset".into()),
            "detach" | "detach-client" | "q" | "quit" => Ok(Some(TuiPromptCommand::Detach)),
            other => Err(format!("Unknown command: {other}")),
        }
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

struct TmuxPromptParser<'a>(&'a str);

impl TmuxPromptParser<'_> {
    fn parse(
        self,
        args: &[String],
        target: impl Fn(&str) -> Option<String>,
    ) -> Result<TuiPromptCommand, String> {
        match self.0 {
            "split-window" | "splitw" => Ok(TuiPromptCommand::InvokeCommand(
                if args.iter().any(|a| a == "-v") {
                    "open_in_pane_bottom"
                } else {
                    "open_in_pane_right"
                },
            )),
            "new-window" | "neww" => Ok(TuiPromptCommand::InvokeCommand("open_in_new_tab")),
            "kill-pane" | "killp" => Ok(TuiPromptCommand::InvokeCommand("close_pane")),
            "break-pane" | "breakp" => Ok(TuiPromptCommand::InvokeCommand("break_pane")),
            "join-pane" | "joinp" | "move-pane" | "movep" => Ok(TuiPromptCommand::JoinPane {
                target: target("-t"),
                vertical: args.iter().any(|a| a == "-v"),
            }),
            "next-layout" | "nextl" => Ok(TuiPromptCommand::InvokeCommand("next_layout")),
            "select-layout" | "selectl" => Self::parse_layout(args),
            "display-panes" | "displayp" => Ok(TuiPromptCommand::InvokeCommand("display_panes")),
            "synchronize-panes" | "sync-panes" => {
                Ok(TuiPromptCommand::InvokeCommand("synchronize_panes"))
            }
            "setw" | "set-window-option" => {
                if args.iter().any(|a| a == "synchronize-panes") {
                    Ok(TuiPromptCommand::InvokeCommand("synchronize_panes"))
                } else {
                    Err(format!("Unknown window option: {}", args.join(" ")))
                }
            }
            "respawn-pane" | "respawnp" => Ok(TuiPromptCommand::InvokeCommand("respawn_pane")),
            "pipe-pane" | "pipep" => Ok(TuiPromptCommand::PipePane {
                path: args.iter().find(|a| !a.starts_with('-')).cloned(),
            }),
            "rename-window" | "renamew" | "rename-tab" => {
                let name = args.join(" ");
                (!name.trim().is_empty())
                    .then_some(TuiPromptCommand::RenameTab { name })
                    .ok_or_else(|| "Usage: :rename-window <name>".into())
            }
            "swap-window" | "swapw" => Ok(TuiPromptCommand::InvokeCommand(
                if args.iter().any(|a| a == "-t" || a == "-1" || a == "prev") {
                    "swap_tab_prev"
                } else {
                    "swap_tab_next"
                },
            )),
            "choose-tree" => Ok(TuiPromptCommand::InvokeCommand("choose_tree")),
            "find-window" | "findw" => {
                let query = args.join(" ");
                Ok(TuiPromptCommand::FindWindow {
                    query: (!query.trim().is_empty()).then_some(query),
                })
            }
            other => Err(format!("Unknown command: {other}")),
        }
    }

    fn parse_layout(args: &[String]) -> Result<TuiPromptCommand, String> {
        match args.first().map(String::as_str) {
            Some("even-horizontal" | "even_horizontal") => {
                Ok(TuiPromptCommand::InvokeCommand("layout_even_horizontal"))
            }
            Some("even-vertical" | "even_vertical") => {
                Ok(TuiPromptCommand::InvokeCommand("layout_even_vertical"))
            }
            Some("main-horizontal" | "main_horizontal") => {
                Ok(TuiPromptCommand::InvokeCommand("layout_main_horizontal"))
            }
            Some("main-vertical" | "main_vertical") => {
                Ok(TuiPromptCommand::InvokeCommand("layout_main_vertical"))
            }
            Some("tiled") => Ok(TuiPromptCommand::InvokeCommand("layout_tiled")),
            _ => Err(
                "Usage: :select-layout <even-horizontal|even-vertical|main-horizontal|main-vertical|tiled>"
                    .into(),
            ),
        }
    }
}

pub(crate) struct PromptPathResolver<'a>(pub(crate) &'a Path);

impl PromptPathResolver<'_> {
    pub(crate) fn expand(&self, raw: &str) -> PathBuf {
        let trimmed = raw.trim();
        let home = TuiFs::home_dir();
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
            TuiPromptParser("new vmux /tmp/vmux").parse(),
            Ok(Some(TuiPromptCommand::NewSpace {
                name: "vmux".into(),
                dir: Some("/tmp/vmux".into()),
            }))
        );
        assert_eq!(
            TuiPromptParser("rename-session work").parse(),
            Ok(Some(TuiPromptCommand::RenameSpace {
                name: "work".into(),
            }))
        );
        assert_eq!(
            TuiPromptParser("project add ~/repo").parse(),
            Ok(Some(TuiPromptCommand::ProjectAdd {
                path: "~/repo".into(),
            }))
        );
        assert_eq!(
            TuiPromptParser("project rm dashboard").parse(),
            Ok(Some(TuiPromptCommand::ProjectRemove {
                target: "dashboard".into(),
            }))
        );
        assert_eq!(
            TuiPromptParser("split-window -v").parse(),
            Ok(Some(TuiPromptCommand::InvokeCommand("open_in_pane_bottom")))
        );
        assert_eq!(
            TuiPromptParser("splitw").parse(),
            Ok(Some(TuiPromptCommand::InvokeCommand("open_in_pane_right")))
        );
        assert_eq!(
            TuiPromptParser("neww").parse(),
            Ok(Some(TuiPromptCommand::InvokeCommand("open_in_new_tab")))
        );
        assert_eq!(
            TuiPromptParser("kill-pane").parse(),
            Ok(Some(TuiPromptCommand::InvokeCommand("close_pane")))
        );
        assert_eq!(
            TuiPromptParser("detach").parse(),
            Ok(Some(TuiPromptCommand::Detach))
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
            TuiPromptParser("setw synchronize-panes").parse(),
            Ok(Some(TuiPromptCommand::InvokeCommand("synchronize_panes")))
        );
        assert_eq!(
            TuiPromptParser("respawn-pane").parse(),
            Ok(Some(TuiPromptCommand::InvokeCommand("respawn_pane")))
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
    }
}
