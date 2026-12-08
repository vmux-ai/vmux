pub use crate::command::ExploreStep;
use crate::command::Source;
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

mod session;
#[cfg(test)]
mod tests;
mod turn;

struct PreviewUrl<'a>(&'a str);

impl PreviewUrl<'_> {
    fn redact(&self) -> Option<String> {
        let value = self.0;
        let quote = value
            .chars()
            .next()
            .filter(|character| matches!(character, '\'' | '"'));
        let unquoted = quote.map_or(value, |quote| value.trim_matches(quote));
        let lower = unquoted.to_ascii_lowercase();
        let scheme_end = lower
            .strip_prefix("http://")
            .map(|_| "http://".len())
            .or_else(|| lower.strip_prefix("https://").map(|_| "https://".len()))?;
        let authority_end = unquoted[scheme_end..]
            .find(['/', '?', '#'])
            .map(|offset| scheme_end + offset)
            .unwrap_or(unquoted.len());
        let authority = &unquoted[scheme_end..authority_end];
        let mut rendered = if let Some((_, host)) = authority.rsplit_once('@') {
            format!(
                "{}•••@{}{}",
                &unquoted[..scheme_end],
                host,
                &unquoted[authority_end..]
            )
        } else {
            unquoted.to_string()
        };
        if let Some(delim) = rendered.find(['?', '#']) {
            rendered.truncate(delim + 1);
            rendered.push('…');
        }
        if let Some(quote) = quote {
            rendered.insert(0, quote);
            rendered.push(quote);
        }
        Some(rendered)
    }
}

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
        self.kind
            .file_paths(&self.arguments, self.file_path.as_deref())
    }

    pub fn edited_paths(&self) -> Vec<String> {
        if let ChatToolArguments::Raw(raw) = &self.arguments {
            return Source::edited_paths(raw);
        }
        Vec::new()
    }

    pub fn command(&self) -> Option<ChatCommand> {
        ChatCommand::from_arguments(self.kind, &self.arguments)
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
        if let Some(icon) = crate::BuiltinIcon::for_shell(program) {
            return Some(icon);
        }
        if let ChatToolArguments::Fields(arguments) = &self.metadata {
            for argument in arguments {
                if argument.name == "shell" {
                    return crate::BuiltinIcon::for_shell(argument.value.text()?);
                }
            }
        }
        None
    }

    pub fn exploration(&self) -> Option<Vec<ExploreStep>> {
        let mut steps = ExploreStep::commands(&self.source)?;
        for step in &mut steps {
            match step {
                ExploreStep::Read { path } | ExploreStep::List { path } => {
                    *path = CommandPreview::from(path).unwrap_or_default();
                }
                ExploreStep::Search { query, path } => {
                    *query = CommandPreview::from(query).unwrap_or_default();
                    *path = CommandPreview::from(path).unwrap_or_default();
                }
            }
        }
        Some(steps)
    }

    fn from_arguments(kind: ChatToolKind, arguments: &ChatToolArguments) -> Option<Self> {
        if kind != ChatToolKind::Command {
            return None;
        }
        let (source, metadata) = match arguments {
            ChatToolArguments::None => return None,
            ChatToolArguments::Fields(arguments) => {
                let source = arguments
                    .iter()
                    .find(|argument| matches!(argument.name.as_str(), "cmd" | "command" | "script"))
                    .and_then(|argument| argument.value.text())?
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
            ChatToolArguments::Value(value) => (value.text()?.to_string(), ChatToolArguments::None),
            ChatToolArguments::Raw(raw) => {
                let metadata = match Source::shell(raw) {
                    Some(shell) => ChatToolArguments::Fields(vec![ChatToolArgument {
                        name: "shell".into(),
                        label: "shell".into(),
                        value: ChatToolArgumentValue::Text(shell),
                    }]),
                    None => ChatToolArguments::None,
                };
                (Source::from_raw(raw)?, metadata)
            }
        };
        let preview = CommandPreview::from(&source)?;
        Some(Self {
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
        self.kind
            .file_paths(&self.arguments, self.file_path.as_deref())
    }

    pub fn edited_paths(&self) -> Vec<String> {
        if let ChatToolArguments::Raw(raw) = &self.arguments {
            return Source::edited_paths(raw);
        }
        Vec::new()
    }

    pub fn command(&self) -> Option<ChatCommand> {
        ChatCommand::from_arguments(self.kind, &self.arguments)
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

impl ChatToolKind {
    fn file_paths(self, arguments: &ChatToolArguments, hint: Option<&str>) -> Vec<String> {
        if matches!(self, Self::ReadFile | Self::ReadSkill | Self::WriteFile)
            && let ChatToolArguments::Value(ChatToolArgumentValue::Path(path)) = arguments
            && !path.trim().is_empty()
        {
            return vec![path.clone()];
        }
        let mut paths = arguments.file_paths();
        if paths.is_empty()
            && matches!(self, Self::ReadFile | Self::ReadSkill | Self::WriteFile)
            && let Some(path) = hint
            && !path.trim().is_empty()
        {
            let script = matches!(arguments, ChatToolArguments::Raw(raw) if Source::is_script(raw));
            if !script {
                paths.push(path.to_string());
            }
        }
        paths
    }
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
            paths = Source::edited_paths(raw);
            for path in Source::file_paths(raw) {
                let Some(path) = CommandPreview::from(&path) else {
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
                    directory = argument.value.text();
                    break;
                }
            }
        }
        if let Some(command) = ChatCommand::from_arguments(ChatToolKind::Command, self) {
            if let Some(steps) = command.exploration() {
                for mut step in steps {
                    if let Some(directory) = directory {
                        step.in_directory(std::path::Path::new(directory));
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
                    argument.collect_paths(&mut paths, false);
                }
            }
            Self::Value(value) => value.collect_paths(&mut paths, false),
            Self::None | Self::Raw(_) => {}
        }
        if let Some(directory) = directory {
            for path in &mut paths {
                let mut step = ExploreStep::Read { path: path.clone() };
                step.in_directory(std::path::Path::new(directory));
                if let ExploreStep::Read { path: resolved } = step {
                    *path = resolved;
                }
            }
        }
        paths
    }
}

struct CommandPreview;

impl CommandPreview {
    fn from(command: &str) -> Option<String> {
        let command = command.lines().next()?.trim();
        if command.is_empty() {
            return None;
        }
        let mut preview = String::new();
        let mut redact_rest = false;
        for token in command.split_whitespace() {
            let rendered = PreviewToken(token).render(&mut redact_rest);
            if !preview.is_empty() {
                preview.push(' ');
            }
            preview.push_str(&rendered);
            if redact_rest {
                preview.push_str(" •••");
                break;
            }
            if preview.chars().count() > 160 {
                preview = preview.chars().take(159).collect();
                preview.push('…');
                break;
            }
        }
        Some(preview)
    }
}

struct PreviewToken<'a>(&'a str);

impl PreviewToken<'_> {
    fn render(&self, redact_rest: &mut bool) -> String {
        let token = self.0;
        if Self::redacts_following(token) {
            *redact_rest = true;
            return token.to_string();
        }
        if token.len() > 2 && matches!(&token[..2], "-u" | "-U") {
            return format!("{}•••", &token[..2]);
        }
        if token.len() > 2 && matches!(&token[..2], "-H" | "-b") {
            *redact_rest = true;
            return token[..2].to_string();
        }
        if let Some(url) = PreviewUrl(token).redact() {
            return url;
        }
        if let Some((name, value)) = token.split_once('=') {
            if Self::sensitive(name) || Self::redacts_value(name) {
                return format!("{name}=•••");
            }
            if let Some(redacted) = PreviewUrl(value).redact() {
                return format!("{name}={redacted}");
            }
        }
        if Self::sensitive(token)
            || matches!(token.to_ascii_lowercase().as_str(), "bearer" | "basic")
        {
            *redact_rest = true;
            return token.to_string();
        }
        if Self::opaque(token) {
            return "•••".to_string();
        }
        token.to_string()
    }

    fn redacts_following(value: &str) -> bool {
        matches!(value, "-H" | "-b" | "-U")
            || matches!(
                value.to_ascii_lowercase().as_str(),
                "-u" | "--user"
                    | "--proxy-user"
                    | "--header"
                    | "--cookie"
                    | "--cookie-jar"
                    | "--cert"
                    | "--key"
            )
    }

    fn redacts_value(value: &str) -> bool {
        matches!(
            value.to_ascii_lowercase().as_str(),
            "--user"
                | "--proxy-user"
                | "--header"
                | "--cookie"
                | "--cookie-jar"
                | "--cert"
                | "--key"
        )
    }

    fn sensitive(value: &str) -> bool {
        let value = value
            .trim_matches(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
            .to_ascii_lowercase();
        [
            "token",
            "password",
            "passwd",
            "secret",
            "credential",
            "authorization",
            "cookie",
            "api_key",
            "apikey",
            "api-key",
            "auth-token",
            "access-token",
            "access_key",
            "private_key",
            "signature",
        ]
        .iter()
        .any(|needle| value.contains(needle))
    }

    fn opaque(value: &str) -> bool {
        let value = value.trim_matches(['\'', '"']);
        value.len() >= 32
            && !value.contains('/')
            && value.chars().all(|ch| {
                ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '+' | '=' | '/')
            })
    }
}

#[vmux_api::contract(recursive, Eq)]
pub struct ChatToolArgument {
    pub name: String,
    pub label: String,
    pub value: ChatToolArgumentValue,
}

impl ChatToolArgument {
    fn collect_paths(&self, paths: &mut Vec<String>, parent_path: bool) {
        if matches!(self.name.as_str(), "cwd" | "workdir" | "dir" | "directory") {
            return;
        }
        let named = parent_path
            || matches!(
                self.name.as_str(),
                "path"
                    | "paths"
                    | "file"
                    | "files"
                    | "file_path"
                    | "file_paths"
                    | "filename"
                    | "filenames"
            );
        self.value.collect_paths(paths, named);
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

impl ChatToolArgumentValue {
    fn collect_paths(&self, paths: &mut Vec<String>, named: bool) {
        match self {
            Self::Path(path) | Self::Text(path)
                if (named || matches!(self, Self::Path(_)))
                    && !path.trim().is_empty()
                    && !paths.contains(path) =>
            {
                paths.push(path.clone());
            }
            Self::List(arguments) | Self::Object(arguments) => {
                for argument in arguments {
                    argument.collect_paths(paths, named);
                }
            }
            _ => {}
        }
    }

    fn text(&self) -> Option<&str> {
        match self {
            Self::Path(value) | Self::Code(value) | Self::Text(value) => Some(value),
            Self::Bool(_) | Self::Number(_) | Self::List(_) | Self::Object(_) | Self::Null => None,
        }
    }
}
