use super::command_parse::TuiPromptCommand;

pub(super) struct TmuxPromptArgs<'a>(pub(super) &'a [String], pub(super) &'a str);

impl From<TmuxPromptArgs<'_>> for Option<String> {
    fn from(TmuxPromptArgs(args, flag): TmuxPromptArgs<'_>) -> Self {
        args.windows(2)
            .find(|pair| pair[0] == flag)
            .map(|pair| pair[1].clone())
    }
}

impl TryFrom<TmuxPromptArgs<'_>> for () {
    type Error = String;

    fn try_from(TmuxPromptArgs(args, cmd): TmuxPromptArgs<'_>) -> Result<Self, String> {
        if args.iter().any(|arg| arg == "-t") {
            return Err(format!(":{cmd} does not support explicit -t targets"));
        }
        Ok(())
    }
}

impl From<TmuxPromptArgs<'_>> for Vec<String> {
    fn from(TmuxPromptArgs(args, value_flags): TmuxPromptArgs<'_>) -> Self {
        let mut out = Self::new();
        let mut idx = 0usize;
        while idx < args.len() {
            let arg = args[idx].as_str();
            if value_flags.split_whitespace().any(|flag| flag == arg) {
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

impl TryFrom<TmuxPromptArgs<'_>> for TuiPromptCommand {
    type Error = String;

    fn try_from(TmuxPromptArgs(args, cmd): TmuxPromptArgs<'_>) -> Result<Self, String> {
        match cmd {
            "rename-window" | "renamew" | "rename-tab" => {
                <()>::try_from(TmuxPromptArgs(args, cmd))?;
                let name = Vec::<String>::from(TmuxPromptArgs(args, "")).join(" ");
                if name.trim().is_empty() {
                    return Err("Usage: :rename-window <name>".into());
                }
                Ok(Self::RenameTab { name })
            }
            "break-pane" | "breakp" => {
                <()>::try_from(TmuxPromptArgs(args, cmd))?;
                Ok(Self::InvokeCommand("break_pane"))
            }
            "join-pane" | "joinp" | "move-pane" | "movep" => Ok(Self::JoinPane {
                target: Option::<String>::from(TmuxPromptArgs(args, "-s"))
                    .or_else(|| Option::<String>::from(TmuxPromptArgs(args, "-t")))
                    .or_else(|| {
                        Vec::<String>::from(TmuxPromptArgs(args, "-s -t"))
                            .into_iter()
                            .next()
                    }),
                vertical: args.iter().any(|a| a == "-v"),
            }),
            "select-layout" | "selectl" => TmuxLayoutCmd::try_from((args, cmd)).map(|c| c.0),
            "next-layout" | "nextl" => {
                <()>::try_from(TmuxPromptArgs(args, cmd))?;
                Ok(Self::InvokeCommand("next_layout"))
            }
            "display-panes" | "displayp" => Ok(Self::InvokeCommand("display_panes")),
            "synchronize-panes" | "sync-panes" => {
                TmuxSyncPanesCmd::try_from((args, cmd, false)).map(|c| c.0)
            }
            "setw" | "set-window-option" => {
                TmuxSyncPanesCmd::try_from((args, cmd, true)).map(|c| c.0)
            }
            "respawn-pane" | "respawnp" => {
                <()>::try_from(TmuxPromptArgs(args, cmd))?;
                Ok(Self::RespawnPane {
                    kill: args.iter().any(|a| a == "-k"),
                })
            }
            "pipe-pane" | "pipep" => {
                <()>::try_from(TmuxPromptArgs(args, cmd))?;
                let pos = Vec::<String>::from(TmuxPromptArgs(args, ""));
                Ok(Self::PipePane {
                    path: (!pos.is_empty()).then(|| pos.join(" ")),
                })
            }
            "swap-window" | "swapw" => Ok(Self::InvokeCommand(
                if args.iter().any(|a| a == "-t" || a == "-1" || a == "prev") {
                    "swap_tab_prev"
                } else {
                    "swap_tab_next"
                },
            )),
            "choose-tree" => Ok(Self::InvokeCommand("choose_tree")),
            "find-window" | "findw" => {
                let query = args.join(" ");
                Ok(Self::FindWindow {
                    query: (!query.trim().is_empty()).then_some(query),
                })
            }
            "list-keys" | "lsk" => Ok(Self::ListKeys),
            "set-option" | "set" => TmuxSetOptionCmd::try_from((args, cmd)).map(|c| c.0),
            "show-options" | "show" => {
                <()>::try_from(TmuxPromptArgs(args, cmd))?;
                Ok(Self::ShowOptions {
                    path: Vec::<String>::from(TmuxPromptArgs(args, ""))
                        .into_iter()
                        .next(),
                })
            }
            "capture-pane" | "capturep" => {
                <()>::try_from(TmuxPromptArgs(args, cmd))?;
                Ok(Self::CapturePane {
                    print: args.iter().any(|a| a == "-p"),
                })
            }
            "send-keys" | "send" => TmuxSendKeysCmd::try_from((args, cmd)).map(|c| c.0),
            "list-buffers" | "lsb" => Ok(Self::ListBuffers),
            "paste-buffer" | "pasteb" => TmuxPasteBufferCmd::try_from(args).map(|c| c.0),
            other => Err(format!("Unknown command: {other}")),
        }
    }
}

struct TmuxLayoutCmd(TuiPromptCommand);

impl TryFrom<(&[String], &str)> for TmuxLayoutCmd {
    type Error = String;

    fn try_from((args, cmd): (&[String], &str)) -> Result<Self, String> {
        <()>::try_from(TmuxPromptArgs(args, cmd))?;
        let preset = Vec::<String>::from(TmuxPromptArgs(args, ""))
            .into_iter()
            .next();
        let command = match preset.as_deref() {
            None => TuiPromptCommand::InvokeCommand("next_layout"),
            Some("even-horizontal" | "even_horizontal") => {
                TuiPromptCommand::InvokeCommand("layout_even_horizontal")
            }
            Some("even-vertical" | "even_vertical") => {
                TuiPromptCommand::InvokeCommand("layout_even_vertical")
            }
            Some("main-horizontal" | "main_horizontal") => {
                TuiPromptCommand::InvokeCommand("layout_main_horizontal")
            }
            Some("main-vertical" | "main_vertical") => {
                TuiPromptCommand::InvokeCommand("layout_main_vertical")
            }
            Some("tiled") => TuiPromptCommand::InvokeCommand("layout_tiled"),
            Some(other) => return Err(format!("Unknown layout preset: {other}")),
        };
        Ok(Self(command))
    }
}

struct TmuxSyncPanesCmd(TuiPromptCommand);

impl TryFrom<(&[String], &str, bool)> for TmuxSyncPanesCmd {
    type Error = String;

    fn try_from((args, cmd, window_option): (&[String], &str, bool)) -> Result<Self, String> {
        <()>::try_from(TmuxPromptArgs(args, cmd))?;
        let pos = Vec::<String>::from(TmuxPromptArgs(args, ""));
        let raw = if window_option {
            match pos.first().map(String::as_str) {
                Some("synchronize-panes") => pos.get(1).map(String::as_str),
                _ => return Err(format!("Unknown window option: {}", args.join(" "))),
            }
        } else {
            pos.first().map(String::as_str)
        };
        let state = match raw {
            None => None,
            Some("on" | "true" | "1") => Some(true),
            Some("off" | "false" | "0") => Some(false),
            Some(other) => return Err(format!("Usage: :synchronize-panes [on|off] (got {other})")),
        };
        Ok(Self(TuiPromptCommand::SynchronizePanes { state }))
    }
}

struct TmuxSetOptionCmd(TuiPromptCommand);

impl TryFrom<(&[String], &str)> for TmuxSetOptionCmd {
    type Error = String;

    fn try_from((args, cmd): (&[String], &str)) -> Result<Self, String> {
        <()>::try_from(TmuxPromptArgs(args, cmd))?;
        let pos = Vec::<String>::from(TmuxPromptArgs(args, ""));
        let Some((path, rest)) = pos.split_first() else {
            return Err("Usage: :set-option <path> <value>".into());
        };
        if rest.is_empty() {
            return Err("Usage: :set-option <path> <value>".into());
        }
        Ok(Self(TuiPromptCommand::SetOption {
            path: path.clone(),
            value: rest.join(" "),
        }))
    }
}

struct TmuxSendKeysCmd(TuiPromptCommand);

impl TryFrom<(&[String], &str)> for TmuxSendKeysCmd {
    type Error = String;

    fn try_from((args, cmd): (&[String], &str)) -> Result<Self, String> {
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
        Ok(Self(TuiPromptCommand::SendKeys { keys, literal, hex }))
    }
}

struct TmuxPasteBufferCmd(TuiPromptCommand);

impl TryFrom<&[String]> for TmuxPasteBufferCmd {
    type Error = String;

    fn try_from(args: &[String]) -> Result<Self, String> {
        let index = match Option::<String>::from(TmuxPromptArgs(args, "-b")) {
            None => None,
            Some(value) => {
                let trimmed = value.strip_prefix("buffer").unwrap_or(&value);
                let parsed = trimmed
                    .parse::<usize>()
                    .map_err(|_| format!("Invalid buffer index: {value}"))?;
                Some(parsed)
            }
        };
        Ok(Self(TuiPromptCommand::PasteBuffer { index }))
    }
}
