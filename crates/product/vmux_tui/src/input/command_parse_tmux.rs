use super::command_parse::{TuiPromptCommand, TuiPromptTokens};

pub(super) struct TmuxPromptArgs<'a>(pub(super) &'a [String]);

impl TmuxPromptArgs<'_> {
    pub(super) fn parse(self, cmd: &str) -> Result<TuiPromptCommand, String> {
        let args = self.0;
        match cmd {
            "rename-window" | "renamew" | "rename-tab" => {
                TuiPromptTokens::reject_target(args, cmd)?;
                let name = TuiPromptTokens::positional(args, &[]).join(" ");
                if name.trim().is_empty() {
                    return Err("Usage: :rename-window <name>".into());
                }
                Ok(TuiPromptCommand::RenameTab { name })
            }
            "break-pane" | "breakp" => {
                TuiPromptTokens::reject_target(args, cmd)?;
                Ok(TuiPromptCommand::InvokeCommand("break_pane"))
            }
            "join-pane" | "joinp" | "move-pane" | "movep" => Ok(TuiPromptCommand::JoinPane {
                target: TuiPromptTokens::flag_value(args, "-s")
                    .or_else(|| TuiPromptTokens::flag_value(args, "-t"))
                    .or_else(|| {
                        TuiPromptTokens::positional(args, &["-s", "-t"])
                            .into_iter()
                            .next()
                    }),
                vertical: args.iter().any(|a| a == "-v"),
            }),
            "select-layout" | "selectl" => TmuxOptionArgs(args).parse_layout(cmd),
            "next-layout" | "nextl" => {
                TuiPromptTokens::reject_target(args, cmd)?;
                Ok(TuiPromptCommand::InvokeCommand("next_layout"))
            }
            "display-panes" | "displayp" => Ok(TuiPromptCommand::InvokeCommand("display_panes")),
            "synchronize-panes" | "sync-panes" => TmuxOptionArgs(args).sync_panes(cmd),
            "setw" | "set-window-option" => TmuxOptionArgs(args).window_option(cmd),
            "respawn-pane" | "respawnp" => {
                TuiPromptTokens::reject_target(args, cmd)?;
                Ok(TuiPromptCommand::RespawnPane {
                    kill: args.iter().any(|a| a == "-k"),
                })
            }
            "pipe-pane" | "pipep" => {
                TuiPromptTokens::reject_target(args, cmd)?;
                let pos = TuiPromptTokens::positional(args, &[]);
                Ok(TuiPromptCommand::PipePane {
                    path: (!pos.is_empty()).then(|| pos.join(" ")),
                })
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
            "list-keys" | "lsk" => Ok(TuiPromptCommand::ListKeys),
            "set-option" | "set" => TmuxOptionArgs(args).set_option(cmd),
            "show-options" | "show" => {
                TuiPromptTokens::reject_target(args, cmd)?;
                Ok(TuiPromptCommand::ShowOptions {
                    path: TuiPromptTokens::positional(args, &[]).into_iter().next(),
                })
            }
            "capture-pane" | "capturep" => {
                TuiPromptTokens::reject_target(args, cmd)?;
                Ok(TuiPromptCommand::CapturePane {
                    print: args.iter().any(|a| a == "-p"),
                })
            }
            "send-keys" | "send" => TmuxKeyArgs(args).send_keys(cmd),
            "list-buffers" | "lsb" => Ok(TuiPromptCommand::ListBuffers),
            "paste-buffer" | "pasteb" => TmuxKeyArgs(args).paste_buffer(),
            other => Err(format!("Unknown command: {other}")),
        }
    }
}

struct TmuxOptionArgs<'a>(&'a [String]);

impl TmuxOptionArgs<'_> {
    fn parse_layout(self, cmd: &str) -> Result<TuiPromptCommand, String> {
        TuiPromptTokens::reject_target(self.0, cmd)?;
        let preset = TuiPromptTokens::positional(self.0, &[]).into_iter().next();
        match preset.as_deref() {
            None => Ok(TuiPromptCommand::InvokeCommand("next_layout")),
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
            Some(other) => Err(format!("Unknown layout preset: {other}")),
        }
    }

    fn sync_panes(self, cmd: &str) -> Result<TuiPromptCommand, String> {
        TuiPromptTokens::reject_target(self.0, cmd)?;
        let pos = TuiPromptTokens::positional(self.0, &[]);
        Self::sync_state(pos.first().map(String::as_str))
    }

    fn window_option(self, cmd: &str) -> Result<TuiPromptCommand, String> {
        TuiPromptTokens::reject_target(self.0, cmd)?;
        let pos = TuiPromptTokens::positional(self.0, &[]);
        match pos.first().map(String::as_str) {
            Some("synchronize-panes") => Self::sync_state(pos.get(1).map(String::as_str)),
            _ => Err(format!("Unknown window option: {}", self.0.join(" "))),
        }
    }

    fn sync_state(raw: Option<&str>) -> Result<TuiPromptCommand, String> {
        let state = match raw {
            None => None,
            Some("on" | "true" | "1") => Some(true),
            Some("off" | "false" | "0") => Some(false),
            Some(other) => return Err(format!("Usage: :synchronize-panes [on|off] (got {other})")),
        };
        Ok(TuiPromptCommand::SynchronizePanes { state })
    }

    fn set_option(self, cmd: &str) -> Result<TuiPromptCommand, String> {
        TuiPromptTokens::reject_target(self.0, cmd)?;
        let pos = TuiPromptTokens::positional(self.0, &[]);
        let Some((path, rest)) = pos.split_first() else {
            return Err("Usage: :set-option <path> <value>".into());
        };
        if rest.is_empty() {
            return Err("Usage: :set-option <path> <value>".into());
        }
        Ok(TuiPromptCommand::SetOption {
            path: path.clone(),
            value: rest.join(" "),
        })
    }
}

struct TmuxKeyArgs<'a>(&'a [String]);

impl TmuxKeyArgs<'_> {
    fn send_keys(self, cmd: &str) -> Result<TuiPromptCommand, String> {
        let args = self.0;
        let (mut literal, mut hex, mut keys, mut idx, mut after_flags) =
            (false, false, Vec::new(), 0usize, false);
        while idx < args.len() {
            let arg = args[idx].as_str();
            if !after_flags && arg == "--" {
                after_flags = true;
                idx += 1;
                continue;
            }
            if !after_flags && arg == "-t" {
                return Err(format!(":{cmd} does not support explicit -t targets"));
            }
            if !after_flags && (arg == "-l" || arg == "--literal") {
                literal = true;
                idx += 1;
                continue;
            }
            if !after_flags && (arg == "-H" || arg == "--hex") {
                hex = true;
                idx += 1;
                continue;
            }
            after_flags = true;
            keys.push(args[idx].clone());
            idx += 1;
        }
        if keys.is_empty() {
            return Err("Usage: :send-keys [-l|-H] <keys...>".into());
        }
        if literal && hex {
            return Err("Cannot combine -l and -H in :send-keys".into());
        }
        Ok(TuiPromptCommand::SendKeys { keys, literal, hex })
    }

    fn paste_buffer(self) -> Result<TuiPromptCommand, String> {
        let index = match TuiPromptTokens::flag_value(self.0, "-b") {
            None => None,
            Some(value) => {
                let trimmed = value.strip_prefix("buffer").unwrap_or(&value);
                let parsed = trimmed
                    .parse::<usize>()
                    .map_err(|_| format!("Invalid buffer index: {value}"))?;
                Some(parsed)
            }
        };
        Ok(TuiPromptCommand::PasteBuffer { index })
    }
}
