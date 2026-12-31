use std::path::Path;

pub use crate::command::ExploreStep;
use crate::command::{ScriptEdits, Source};
use preview::CommandPreview;
pub use session::{
    ChatItem, ChatTurn, PromptHistory, PromptHistoryRequest, ResumableSessionEntry,
    ResumableSessions, ResumeListRequest, ResumeSession, SlashCommand, SlashCommandEntry,
    SlashCommands, WORKING_VERB_IDS,
};
pub use turn::{
    ChatActivityKind, ChatBlock, ChatDiff, ChatDiffLine, ChatDiffLineKind, ChatPlanItem,
    ChatPlanStatus, ChatPlanStep, ChatSubagent, ChatSubagentState, ChatSubagentStatus,
    ChatSubagentSummary, ChatTurnRow,
};

mod preview;
mod session;
#[cfg(test)]
mod tests;
mod turn;

#[vmux_api::contract(Default, Eq)]
pub struct ChatToolCall {
    pub index: u32,
    pub name: String,
    pub kind: ChatToolKind,
    pub activity: ChatActivityKind,
    pub fallback_label: String,
    pub file_path: Option<String>,
    pub arguments: ChatToolArguments,
    pub children: Vec<ChatToolChild>,
    pub live: bool,
}

impl From<&ChatToolCall> for Vec<String> {
    fn from(call: &ChatToolCall) -> Self {
        if matches!(
            call.kind,
            ChatToolKind::ReadFile | ChatToolKind::ReadSkill | ChatToolKind::WriteFile
        ) && let ChatToolArguments::Value(ChatToolArgumentValue::Path(path)) = &call.arguments
            && !path.trim().is_empty()
        {
            return vec![path.clone()];
        }
        let mut paths = Self::from(&call.arguments);
        if paths.is_empty()
            && matches!(
                call.kind,
                ChatToolKind::ReadFile | ChatToolKind::ReadSkill | ChatToolKind::WriteFile
            )
            && let Some(path) = call.file_path.as_deref()
            && !path.trim().is_empty()
            && !matches!(&call.arguments, ChatToolArguments::Raw(raw) if bool::from(Source(raw)))
        {
            paths.push(path.to_string());
        }
        paths
    }
}

impl TryFrom<&ChatToolCall> for ChatCommand {
    type Error = ();

    fn try_from(call: &ChatToolCall) -> Result<Self, Self::Error> {
        Self::try_from((call.kind, &call.arguments))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ChatToolEdits<'a>(pub &'a ChatToolArguments);

impl From<ChatToolEdits<'_>> for Vec<String> {
    fn from(input: ChatToolEdits<'_>) -> Self {
        if let ChatToolArguments::Raw(raw) = input.0 {
            return Self::from(ScriptEdits(raw.as_str()));
        }
        Self::new()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatCommand {
    pub source: String,
    pub preview: String,
    pub metadata: ChatToolArguments,
}

impl From<&ChatCommand> for Option<crate::BuiltinIcon> {
    fn from(command: &ChatCommand) -> Self {
        let program = command
            .source
            .split_whitespace()
            .next()?
            .trim_matches(['\'', '"']);
        if let Ok(icon) = crate::BuiltinIcon::try_from(crate::icon::ShellIcon(program)) {
            return Some(icon);
        }
        if let ChatToolArguments::Fields(arguments) = &command.metadata {
            for argument in arguments {
                if argument.name == "shell" {
                    return crate::BuiltinIcon::try_from(crate::icon::ShellIcon(
                        Option::<&str>::from(&argument.value)?,
                    ))
                    .ok();
                }
            }
        }
        None
    }
}

impl From<&ChatCommand> for Option<Vec<ExploreStep>> {
    fn from(command: &ChatCommand) -> Self {
        let mut steps = Self::from(Source(&command.source))?;
        for step in &mut steps {
            match step {
                ExploreStep::Read { path } | ExploreStep::List { path } => {
                    *path = Option::<String>::from(CommandPreview(path)).unwrap_or_default();
                }
                ExploreStep::Search { query, path } => {
                    *query = Option::<String>::from(CommandPreview(query)).unwrap_or_default();
                    *path = Option::<String>::from(CommandPreview(path)).unwrap_or_default();
                }
            }
        }
        Some(steps)
    }
}

impl TryFrom<(ChatToolKind, &ChatToolArguments)> for ChatCommand {
    type Error = ();

    fn try_from(
        (kind, arguments): (ChatToolKind, &ChatToolArguments),
    ) -> Result<Self, Self::Error> {
        if kind != ChatToolKind::Command {
            return Err(());
        }
        let (source, metadata) = match arguments {
            ChatToolArguments::None => return Err(()),
            ChatToolArguments::Fields(arguments) => {
                let source = arguments
                    .iter()
                    .find(|argument| matches!(argument.name.as_str(), "cmd" | "command" | "script"))
                    .and_then(|argument| Option::<&str>::from(&argument.value))
                    .ok_or(())?
                    .to_string();
                let metadata = arguments
                    .iter()
                    .filter(|argument| {
                        !matches!(argument.name.as_str(), "cmd" | "command" | "script")
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                let metadata = if metadata.is_empty() {
                    ChatToolArguments::None
                } else {
                    ChatToolArguments::Fields(metadata)
                };
                (source, metadata)
            }
            ChatToolArguments::Value(value) => (
                Option::<&str>::from(value).ok_or(())?.to_string(),
                ChatToolArguments::None,
            ),
            ChatToolArguments::Raw(raw) => {
                let (source, shell) =
                    Option::<(String, Option<String>)>::from(Source(raw)).ok_or(())?;
                let metadata = match shell {
                    Some(shell) => ChatToolArguments::Fields(vec![ChatToolArgument {
                        name: "shell".into(),
                        label: "shell".into(),
                        value: ChatToolArgumentValue::Text(shell),
                    }]),
                    None => ChatToolArguments::None,
                };
                (source, metadata)
            }
        };
        let preview = Option::<String>::from(CommandPreview(&source)).ok_or(())?;
        Ok(Self {
            source,
            preview,
            metadata,
        })
    }
}

#[vmux_api::contract(Eq)]
pub enum ChatToolChild {
    Tool(ChatToolChildCall),
    Subagent(ChatSubagentSummary),
    Result {
        index: u32,
        content: String,
        is_error: bool,
    },
}

impl From<&ChatToolChild> for u32 {
    fn from(child: &ChatToolChild) -> Self {
        match child {
            ChatToolChild::Tool(call) => call.index,
            ChatToolChild::Subagent(subagent) => subagent.index,
            ChatToolChild::Result { index, .. } => *index,
        }
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct ChatToolChildCall {
    pub index: u32,
    pub name: String,
    pub kind: ChatToolKind,
    pub activity: ChatActivityKind,
    pub fallback_label: String,
    pub file_path: Option<String>,
    pub arguments: ChatToolArguments,
}

impl From<&ChatToolChildCall> for Vec<String> {
    fn from(call: &ChatToolChildCall) -> Self {
        if matches!(
            call.kind,
            ChatToolKind::ReadFile | ChatToolKind::ReadSkill | ChatToolKind::WriteFile
        ) && let ChatToolArguments::Value(ChatToolArgumentValue::Path(path)) = &call.arguments
            && !path.trim().is_empty()
        {
            return vec![path.clone()];
        }
        let mut paths = Self::from(&call.arguments);
        if paths.is_empty()
            && matches!(
                call.kind,
                ChatToolKind::ReadFile | ChatToolKind::ReadSkill | ChatToolKind::WriteFile
            )
            && let Some(path) = call.file_path.as_deref()
            && !path.trim().is_empty()
            && !matches!(&call.arguments, ChatToolArguments::Raw(raw) if bool::from(Source(raw)))
        {
            paths.push(path.to_string());
        }
        paths
    }
}

impl TryFrom<&ChatToolChildCall> for ChatCommand {
    type Error = ();

    fn try_from(call: &ChatToolChildCall) -> Result<Self, Self::Error> {
        Self::try_from((call.kind, &call.arguments))
    }
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum ChatToolKind {
    Guardian,
    ReadFile,
    ReadSkill,
    WriteFile,
    Layout,
    Worktree,
    Image,
    Screenshot,
    OpenPage,
    Browser,
    Search,
    Command,
    #[default]
    Other,
}

#[vmux_api::contract(Default, Eq)]
pub enum ChatToolArguments {
    #[default]
    None,
    Fields(Vec<ChatToolArgument>),
    Value(ChatToolArgumentValue),
    Raw(String),
}

impl From<&ChatToolArguments> for Vec<String> {
    fn from(arguments: &ChatToolArguments) -> Self {
        let mut paths = Self::new();
        if let ChatToolArguments::Raw(raw) = arguments {
            paths = Self::from(ScriptEdits(raw.as_str()));
            for path in Self::from(Source(raw)) {
                let Some(path) = Option::<String>::from(CommandPreview(&path)) else {
                    continue;
                };
                if !paths.contains(&path) {
                    paths.push(path);
                }
            }
            return paths;
        }
        let mut directory = None;
        if let ChatToolArguments::Fields(arguments) = arguments {
            for argument in arguments {
                if matches!(argument.name.as_str(), "workdir" | "cwd") {
                    directory = Option::<&str>::from(&argument.value);
                    break;
                }
            }
        }
        if let Ok(command) = ChatCommand::try_from((ChatToolKind::Command, arguments)) {
            if let Some(steps) = Option::<Vec<ExploreStep>>::from(&command) {
                for mut step in steps {
                    if let Some(directory) = directory {
                        step = ExploreStep::from((step, Path::new(directory)));
                    }
                    if let ExploreStep::Read { path } = step
                        && !paths.contains(&path)
                    {
                        paths.push(path);
                    }
                }
            }
            return paths;
        }
        match arguments {
            ChatToolArguments::Fields(arguments) => {
                for argument in arguments {
                    for path in Self::from(argument) {
                        if !paths.contains(&path) {
                            paths.push(path);
                        }
                    }
                }
            }
            ChatToolArguments::Value(value) => {
                for path in Self::from(value) {
                    if !paths.contains(&path) {
                        paths.push(path);
                    }
                }
            }
            ChatToolArguments::None | ChatToolArguments::Raw(_) => {}
        }
        if let Some(directory) = directory {
            for path in &mut paths {
                let step = ExploreStep::from((
                    ExploreStep::Read { path: path.clone() },
                    Path::new(directory),
                ));
                if let ExploreStep::Read { path: resolved } = step {
                    *path = resolved;
                }
            }
        }
        paths
    }
}

#[vmux_api::contract(recursive, Eq)]
pub struct ChatToolArgument {
    pub name: String,
    pub label: String,
    pub value: ChatToolArgumentValue,
}

impl From<&ChatToolArgument> for Vec<String> {
    fn from(argument: &ChatToolArgument) -> Self {
        let mut paths = Self::new();
        let mut stack = vec![(Some(argument.name.as_str()), &argument.value, false)];
        while let Some((name, value, parent_path)) = stack.pop() {
            if let Some(name) = name
                && matches!(name, "cwd" | "workdir" | "dir" | "directory")
            {
                continue;
            }
            let named = parent_path
                || name.is_some_and(|name| {
                    matches!(
                        name,
                        "path"
                            | "paths"
                            | "file"
                            | "files"
                            | "file_path"
                            | "file_paths"
                            | "filename"
                            | "filenames"
                    )
                });
            match value {
                ChatToolArgumentValue::Path(path) | ChatToolArgumentValue::Text(path)
                    if (named || matches!(value, ChatToolArgumentValue::Path(_)))
                        && !path.trim().is_empty()
                        && !paths.contains(path) =>
                {
                    paths.push(path.clone());
                }
                ChatToolArgumentValue::List(arguments)
                | ChatToolArgumentValue::Object(arguments) => {
                    for argument in arguments.iter().rev() {
                        stack.push((Some(argument.name.as_str()), &argument.value, named));
                    }
                }
                _ => {}
            }
        }
        paths
    }
}

#[vmux_api::contract(recursive, Eq)]
pub enum ChatToolArgumentValue {
    Path(String),
    Code(String),
    Text(String),
    Bool(bool),
    Number(String),
    List(Vec<ChatToolArgument>),
    Object(Vec<ChatToolArgument>),
    Null,
}

impl From<&ChatToolArgumentValue> for Vec<String> {
    fn from(value: &ChatToolArgumentValue) -> Self {
        let mut paths = Self::new();
        match value {
            ChatToolArgumentValue::Path(path) if !path.trim().is_empty() => {
                paths.push(path.clone());
            }
            ChatToolArgumentValue::List(arguments) | ChatToolArgumentValue::Object(arguments) => {
                for argument in arguments {
                    for path in Self::from(argument) {
                        if !paths.contains(&path) {
                            paths.push(path);
                        }
                    }
                }
            }
            _ => {}
        }
        paths
    }
}

impl<'a> From<&'a ChatToolArgumentValue> for Option<&'a str> {
    fn from(value: &'a ChatToolArgumentValue) -> Self {
        match value {
            ChatToolArgumentValue::Path(value)
            | ChatToolArgumentValue::Code(value)
            | ChatToolArgumentValue::Text(value) => Some(value),
            ChatToolArgumentValue::Bool(_)
            | ChatToolArgumentValue::Number(_)
            | ChatToolArgumentValue::List(_)
            | ChatToolArgumentValue::Object(_)
            | ChatToolArgumentValue::Null => None,
        }
    }
}
