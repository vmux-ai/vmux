use std::path::Path;

pub use crate::command::ExploreStep;
use crate::command::{ScriptCalls, Source};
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

impl ChatToolCall {
    pub fn file_paths(&self) -> Vec<String> {
        if matches!(
            self.kind,
            ChatToolKind::ReadFile | ChatToolKind::ReadSkill | ChatToolKind::WriteFile
        ) && let ChatToolArguments::Value(ChatToolArgumentValue::Path(path)) = &self.arguments
            && !path.trim().is_empty()
        {
            return vec![path.clone()];
        }
        let mut paths = self.arguments.file_paths();
        if paths.is_empty()
            && matches!(
                self.kind,
                ChatToolKind::ReadFile | ChatToolKind::ReadSkill | ChatToolKind::WriteFile
            )
            && let Some(path) = self.file_path.as_deref()
            && !path.trim().is_empty()
            && !matches!(&self.arguments, ChatToolArguments::Raw(raw) if bool::from(Source(raw)))
        {
            paths.push(path.to_string());
        }
        paths
    }

    pub fn edited_paths(&self) -> Vec<String> {
        if let ChatToolArguments::Raw(raw) = &self.arguments {
            return ScriptCalls::from(raw.as_str()).edits;
        }
        Vec::new()
    }

    pub fn command(&self) -> Option<ChatCommand> {
        ChatCommand::try_from((self.kind, &self.arguments)).ok()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatCommand {
    pub source: String,
    pub preview: String,
    pub metadata: ChatToolArguments,
}

impl ChatCommand {
    pub fn shell_icon(&self) -> Option<crate::BuiltinIcon> {
        let program = self
            .source
            .split_whitespace()
            .next()?
            .trim_matches(['\'', '"']);
        if let Ok(icon) = crate::BuiltinIcon::try_from(crate::icon::ShellIcon(program)) {
            return Some(icon);
        }
        if let ChatToolArguments::Fields(arguments) = &self.metadata {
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

    pub fn exploration(&self) -> Option<Vec<ExploreStep>> {
        let mut steps = Option::<Vec<ExploreStep>>::from(Source(&self.source))?;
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

impl ChatToolChild {
    pub fn index(&self) -> u32 {
        match self {
            Self::Tool(call) => call.index,
            Self::Subagent(subagent) => subagent.index,
            Self::Result { index, .. } => *index,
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

impl ChatToolChildCall {
    pub fn file_paths(&self) -> Vec<String> {
        if matches!(
            self.kind,
            ChatToolKind::ReadFile | ChatToolKind::ReadSkill | ChatToolKind::WriteFile
        ) && let ChatToolArguments::Value(ChatToolArgumentValue::Path(path)) = &self.arguments
            && !path.trim().is_empty()
        {
            return vec![path.clone()];
        }
        let mut paths = self.arguments.file_paths();
        if paths.is_empty()
            && matches!(
                self.kind,
                ChatToolKind::ReadFile | ChatToolKind::ReadSkill | ChatToolKind::WriteFile
            )
            && let Some(path) = self.file_path.as_deref()
            && !path.trim().is_empty()
            && !matches!(&self.arguments, ChatToolArguments::Raw(raw) if bool::from(Source(raw)))
        {
            paths.push(path.to_string());
        }
        paths
    }

    pub fn edited_paths(&self) -> Vec<String> {
        if let ChatToolArguments::Raw(raw) = &self.arguments {
            return ScriptCalls::from(raw.as_str()).edits;
        }
        Vec::new()
    }

    pub fn command(&self) -> Option<ChatCommand> {
        ChatCommand::try_from((self.kind, &self.arguments)).ok()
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

impl ChatToolArguments {
    pub fn file_paths(&self) -> Vec<String> {
        let mut paths = Vec::new();
        if let Self::Raw(raw) = self {
            paths = ScriptCalls::from(raw.as_str()).edits;
            for path in Vec::<String>::from(Source(raw)) {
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
        if let Self::Fields(arguments) = self {
            for argument in arguments {
                if matches!(argument.name.as_str(), "workdir" | "cwd") {
                    directory = Option::<&str>::from(&argument.value);
                    break;
                }
            }
        }
        if let Ok(command) = ChatCommand::try_from((ChatToolKind::Command, self)) {
            if let Some(steps) = command.exploration() {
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
        match self {
            Self::Fields(arguments) => {
                for argument in arguments {
                    for path in Vec::<String>::from(argument) {
                        if !paths.contains(&path) {
                            paths.push(path);
                        }
                    }
                }
            }
            Self::Value(value) => {
                for path in Vec::<String>::from(value) {
                    if !paths.contains(&path) {
                        paths.push(path);
                    }
                }
            }
            Self::None | Self::Raw(_) => {}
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
