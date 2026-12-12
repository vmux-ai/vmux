use std::path::{Path, PathBuf};

use crate::driver::io::TuiFs;
use crate::theme::ThemePreset;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TuiPromptCommand {
    NewSpace { name: String, dir: Option<String> },
    RenameSpace { name: String },
    DeleteSpace { target: Option<String> },
    SwitchSpace { target: String },
    ProjectAdd { path: String },
    ProjectRemove { target: String },
    ChangeDir { path: String },
    InvokeCommand(&'static str),
    Theme(ThemePreset),
    Detach,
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
            "split-window" | "splitw" => {
                let id = if args.iter().any(|a| a == "-v") {
                    "open_in_pane_bottom"
                } else {
                    "open_in_pane_right"
                };
                Ok(Some(TuiPromptCommand::InvokeCommand(id)))
            }
            "new-window" | "neww" => Ok(Some(TuiPromptCommand::InvokeCommand("open_in_new_tab"))),
            "kill-pane" | "killp" => Ok(Some(TuiPromptCommand::InvokeCommand("close_pane"))),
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
    }
}
