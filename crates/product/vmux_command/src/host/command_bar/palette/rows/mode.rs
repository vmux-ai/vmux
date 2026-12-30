use crate::CommandPaletteSurface;
use vmux_api::chat::SlashCommandEntry;
use vmux_api::command_bar::{
    AgentModels, AgentModes, CommandBarOpenEvent, CommandBarPicker, PaletteMode,
};
use vmux_api::open_target::OpenTarget;
use vmux_path::NavigationText;
use vmux_ui::i18n::translate;

#[derive(Clone, Copy)]
pub(crate) struct PaletteQuery<'a>(pub(crate) &'a str);

impl From<PaletteQuery<'_>> for Option<String> {
    fn from(query: PaletteQuery<'_>) -> Self {
        if !query.only_files() {
            return None;
        }
        let trimmed = query.0.trim().strip_prefix('@')?.trim_start();
        if let Some(rest) = trimmed.strip_prefix("file://") {
            return Some(rest.to_string());
        }
        if NavigationText::new(trimmed).looks_like_path() {
            return Some(trimmed.to_string());
        }
        if trimmed.is_empty() {
            return Some(String::new());
        }
        if trimmed.contains("://") || NavigationText::new(trimmed).is_data_uri() {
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

impl<'a> PaletteQuery<'a> {
    pub(crate) fn opens_at_end(self, asserted: Option<&CommandBarPicker>) -> bool {
        if asserted.is_none() && self.0.trim() == "@" {
            return true;
        }
        let mode = PaletteMode::from(ModeInput {
            query: self.0,
            asserted: asserted.cloned(),
            slash_commands: &[],
        });
        let prefix = match mode {
            PaletteMode::Ex => ":",
            PaletteMode::Command => ">",
            PaletteMode::Path | PaletteMode::Slash => "/",
            PaletteMode::Search | PaletteMode::Url | PaletteMode::Picking(_) => "",
        };
        !prefix.is_empty() && self.0 == prefix
    }

    pub(crate) fn parse_ex_line(self) -> Option<String> {
        let body = self.0.strip_prefix(':')?.trim();
        (!body.is_empty()).then(|| body.to_string())
    }

    pub(crate) fn only_files(self) -> bool {
        self.0.trim_start().starts_with('@')
    }

    #[cfg(test)]
    pub(crate) fn parse_completion_query(self) -> Option<String> {
        Option::from(self)
    }

    #[cfg(test)]
    pub(super) fn slash_token(self) -> Option<(&'a str, &'a str)> {
        Option::from(self)
    }

    pub(crate) fn is_prompt(self) -> bool {
        let query = self.0.trim();
        !query.is_empty()
            && !query.starts_with('@')
            && !query.starts_with('>')
            && !NavigationText::new(query).looks_like_url()
            && !(query.starts_with('/')
                || query.starts_with('~')
                || query.starts_with("./")
                || query.starts_with("../"))
    }

    pub(crate) fn opens_typed_url_on_enter(
        self,
        open_target: Option<OpenTarget>,
        navigating: bool,
    ) -> bool {
        let query = self.0.trim();
        matches!(open_target, Some(OpenTarget::InPlace))
            && !navigating
            && !query.is_empty()
            && !query.starts_with('@')
            && !self.0.trim_start().starts_with('>')
            && NavigationText::new(query).looks_like_url()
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
                .any(|command| command.command.name().starts_with(&lowered))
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

impl PaletteOpenSpec<'_> {
    pub(super) fn mode(self, query: &str) -> PaletteMode {
        PaletteMode::from(ModeInput {
            query,
            asserted: self.0.picker.clone(),
            slash_commands: &self.0.prompt_context.slash_commands,
        })
    }

    pub(super) fn placeholder(self, mode: &PaletteMode, surface: CommandPaletteSurface) -> String {
        if matches!(mode, PaletteMode::Picking(_)) {
            return self.0.picker_placeholder.clone();
        }
        if matches!(mode, PaletteMode::Ex) {
            return translate("command-ex-placeholder");
        }
        match surface {
            CommandPaletteSurface::Start => translate("command-search-ask"),
            CommandPaletteSurface::Modal => {
                if matches!(self.0.target, Some(OpenTarget::InNewStack)) {
                    translate("command-new-tab-placeholder")
                } else {
                    translate("command-placeholder")
                }
            }
        }
    }
}
