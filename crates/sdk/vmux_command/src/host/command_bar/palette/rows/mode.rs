use crate::CommandPaletteSurface;
use vmux_api::chat::SlashCommandEntry;
use vmux_api::command_bar::{
    AgentModels, AgentModes, CommandBarOpenEvent, CommandBarPicker, PaletteMode,
};
use vmux_api::open_target::OpenTarget;
use vmux_i18n::translate;
use vmux_path::{NavigationAnalysis, NavigationText};

#[derive(Clone, Copy)]
pub(crate) struct PaletteQuery<'a>(pub(crate) &'a str);

impl From<PaletteQuery<'_>> for Option<String> {
    fn from(query: PaletteQuery<'_>) -> Self {
        if !query.0.trim_start().starts_with('@') {
            return None;
        }
        let trimmed = query.0.trim().strip_prefix('@')?.trim_start();
        if let Some(rest) = trimmed.strip_prefix("file://") {
            return Some(rest.to_string());
        }
        if NavigationAnalysis::from(NavigationText(trimmed)).looks_like_path {
            return Some(trimmed.to_string());
        }
        if trimmed.is_empty() {
            return Some(String::new());
        }
        if trimmed.contains("://") || NavigationAnalysis::from(NavigationText(trimmed)).is_data_uri
        {
            return None;
        }
        Some(trimmed.to_string())
    }
}

impl<'a> From<PaletteQuery<'a>> for Option<(&'a str, &'a str)> {
    fn from(query: PaletteQuery<'a>) -> Self {
        let rest = query.0.trim_start().strip_prefix('/')?;
        let (name, tail) = match rest.find(char::is_whitespace) {
            Some(at) => rest
                .split_at_checked(at)
                .map_or((rest, ""), |(left, right)| (left, right.trim_start())),
            None => (rest, ""),
        };
        if name.is_empty() {
            return None;
        }
        let named = name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_');
        named.then_some((name, tail))
    }
}

impl From<PaletteQuery<'_>> for bool {
    fn from(query: PaletteQuery<'_>) -> Self {
        let query = query.0.trim();
        !query.is_empty()
            && !query.starts_with('@')
            && !query.starts_with('>')
            && !NavigationAnalysis::from(NavigationText(query)).looks_like_url
            && !(query.starts_with('/')
                || query.starts_with('~')
                || query.starts_with("./")
                || query.starts_with("../"))
    }
}

pub(crate) type QueryOpensAtEndFn<'a> = Box<dyn FnOnce(Option<&CommandBarPicker>) -> bool + 'a>;

impl<'a> From<PaletteQuery<'a>> for QueryOpensAtEndFn<'a> {
    fn from(query: PaletteQuery<'a>) -> Self {
        Box::new(move |asserted| {
            if asserted.is_none() && query.0.trim() == "@" {
                return true;
            }
            let mode = PaletteMode::from(ModeInput {
                query: query.0,
                asserted: asserted.cloned(),
                slash_commands: &[],
            });
            let prefix = match mode {
                PaletteMode::Ex => ":",
                PaletteMode::Command => ">",
                PaletteMode::Path | PaletteMode::Slash => "/",
                PaletteMode::Search | PaletteMode::Url | PaletteMode::Picking(_) => "",
            };
            !prefix.is_empty() && query.0 == prefix
        })
    }
}

pub(crate) type QueryOpensTypedUrlFn<'a> = Box<dyn FnOnce(Option<OpenTarget>, bool) -> bool + 'a>;

impl<'a> From<PaletteQuery<'a>> for QueryOpensTypedUrlFn<'a> {
    fn from(query: PaletteQuery<'a>) -> Self {
        Box::new(move |open_target, navigating| {
            let trimmed = query.0.trim();
            matches!(open_target, Some(OpenTarget::InPlace))
                && !navigating
                && !trimmed.is_empty()
                && !trimmed.starts_with('@')
                && !query.0.trim_start().starts_with('>')
                && NavigationAnalysis::from(NavigationText(trimmed)).looks_like_url
        })
    }
}

#[cfg(test)]
impl<'a> PaletteQuery<'a> {
    pub(crate) fn parse_completion_query(self) -> Option<String> {
        Option::from(self)
    }

    pub(super) fn slash_token(self) -> Option<(&'a str, &'a str)> {
        Option::from(self)
    }
}

struct ModeInput<'a> {
    query: &'a str,
    asserted: Option<CommandBarPicker>,
    slash_commands: &'a [SlashCommandEntry],
}

impl From<ModeInput<'_>> for PaletteMode {
    fn from(input: ModeInput<'_>) -> Self {
        if let Some(picker) = input.asserted {
            return Self::Picking(picker);
        }
        if input.query.starts_with(':') {
            return Self::Ex;
        }
        let trimmed = input.query.trim();
        if trimmed.starts_with('@') {
            return Self::Path;
        }
        if trimmed.starts_with('>') {
            return Self::Command;
        }
        let names_slash = if trimmed == "/" {
            !input.slash_commands.is_empty()
        } else if let Some((name, _)) = Option::<(&str, &str)>::from(PaletteQuery(input.query)) {
            let lowered = name.to_lowercase();
            input
                .slash_commands
                .iter()
                .any(|command| command.command.as_ref().starts_with(&lowered))
        } else {
            false
        };
        if names_slash {
            return Self::Slash;
        }
        if trimmed.starts_with('/') || trimmed.starts_with('~') {
            return Self::Path;
        }
        if trimmed.contains("://") || (trimmed.contains('.') && !trimmed.contains(' ')) {
            return Self::Url;
        }
        Self::Search
    }
}

pub(super) struct AgentModelsLookup<'a, 'b>(pub(super) &'a CommandBarOpenEvent, pub(super) &'b str);

impl<'a> From<AgentModelsLookup<'a, '_>> for Option<&'a AgentModels> {
    fn from(AgentModelsLookup(state, target_url): AgentModelsLookup<'a, '_>) -> Self {
        if target_url.is_empty() {
            return None;
        }
        let target = target_url.trim_end_matches('/');
        state
            .agent_models
            .iter()
            .find(|row| row.url.trim_end_matches('/') == target)
    }
}

pub(super) struct AgentModesLookup<'a, 'b>(pub(super) &'a CommandBarOpenEvent, pub(super) &'b str);

impl<'a> From<AgentModesLookup<'a, '_>> for Option<&'a AgentModes> {
    fn from(AgentModesLookup(state, target_url): AgentModesLookup<'a, '_>) -> Self {
        if target_url.is_empty() {
            return None;
        }
        let target = target_url.trim_end_matches('/');
        state
            .agent_modes
            .iter()
            .find(|row| row.url.trim_end_matches('/') == target)
    }
}

#[derive(Clone, Copy)]
pub(super) struct PaletteOpenSpec<'a>(pub(super) &'a CommandBarOpenEvent);

pub(super) type OpenSpecModeFn<'a> = Box<dyn FnOnce(&str) -> PaletteMode + 'a>;

impl<'a> From<PaletteOpenSpec<'a>> for OpenSpecModeFn<'a> {
    fn from(spec: PaletteOpenSpec<'a>) -> Self {
        Box::new(move |query| {
            PaletteMode::from(ModeInput {
                query,
                asserted: spec.0.picker.clone(),
                slash_commands: &spec.0.prompt_context.slash_commands,
            })
        })
    }
}

pub(super) type OpenSpecPlaceholderFn<'a> =
    Box<dyn FnOnce(&PaletteMode, CommandPaletteSurface) -> String + 'a>;

impl<'a> From<PaletteOpenSpec<'a>> for OpenSpecPlaceholderFn<'a> {
    fn from(spec: PaletteOpenSpec<'a>) -> Self {
        Box::new(move |mode, surface| {
            if matches!(mode, PaletteMode::Picking(_)) {
                return spec.0.picker_placeholder.clone();
            }
            if matches!(mode, PaletteMode::Ex) {
                return translate("command-ex-placeholder");
            }
            match surface {
                CommandPaletteSurface::Start => translate("command-search-ask"),
                CommandPaletteSurface::Modal => {
                    if matches!(spec.0.target, Some(OpenTarget::InNewStack)) {
                        translate("command-new-tab-placeholder")
                    } else {
                        translate("command-placeholder")
                    }
                }
            }
        })
    }
}
