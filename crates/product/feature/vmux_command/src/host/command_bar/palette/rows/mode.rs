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

impl<'a> PaletteQuery<'a> {
    pub(crate) fn opens_at_end(self, asserted: Option<&CommandBarPicker>) -> bool {
        if asserted.is_none() && self.0.trim() == "@" {
            return true;
        }
        let prefix = match PaletteOpenSpec::mode_for(self.0, asserted.cloned(), &[]) {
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

    pub(crate) fn parse_completion_query(self) -> Option<String> {
        if !self.only_files() {
            return None;
        }
        let trimmed = self.0.trim().strip_prefix('@')?.trim_start();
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

    pub(super) fn names_a_file(self) -> bool {
        for term in self.0.split_whitespace() {
            if term.contains('/') {
                return true;
            }
            let Some((stem, extension)) = term.rsplit_once('.') else {
                continue;
            };
            if stem.is_empty() || extension.is_empty() || extension.len() > 5 {
                continue;
            }
            if extension.chars().all(|ch| ch.is_ascii_alphanumeric()) {
                return true;
            }
        }
        false
    }

    pub(super) fn slash_token(self) -> Option<(&'a str, &'a str)> {
        let rest = self.0.trim_start().strip_prefix('/')?;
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

#[derive(Clone, Copy)]
pub(super) struct PaletteOpenSpec<'a>(pub(super) &'a CommandBarOpenEvent);

impl<'a> PaletteOpenSpec<'a> {
    pub(super) fn mode(self, query: &str) -> PaletteMode {
        Self::mode_for(
            query,
            self.0.picker.clone(),
            &self.0.prompt_context.slash_commands,
        )
    }

    fn mode_for(
        query: &str,
        asserted: Option<CommandBarPicker>,
        slash_commands: &[SlashCommandEntry],
    ) -> PaletteMode {
        if let Some(picker) = asserted {
            return PaletteMode::Picking(picker);
        }
        if query.starts_with(':') {
            return PaletteMode::Ex;
        }
        let trimmed = query.trim();
        if trimmed.starts_with('@') {
            return PaletteMode::Path;
        }
        if trimmed.starts_with('>') {
            return PaletteMode::Command;
        }
        if Self::names_slash_command(query, slash_commands) {
            return PaletteMode::Slash;
        }
        if trimmed.starts_with('/') || trimmed.starts_with('~') {
            return PaletteMode::Path;
        }
        if trimmed.contains("://") || (trimmed.contains('.') && !trimmed.contains(' ')) {
            return PaletteMode::Url;
        }
        PaletteMode::Search
    }

    fn names_slash_command(query: &str, slash_commands: &[SlashCommandEntry]) -> bool {
        if query.trim() == "/" {
            return !slash_commands.is_empty();
        }
        let Some((name, _)) = PaletteQuery(query).slash_token() else {
            return false;
        };
        let lowered = name.to_lowercase();
        slash_commands
            .iter()
            .any(|command| command.command.name().starts_with(&lowered))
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

    pub(super) fn find_agent_models(self, target_url: &str) -> Option<&'a AgentModels> {
        if target_url.is_empty() {
            return None;
        }
        let target = target_url.trim_end_matches('/');
        self.0
            .agent_models
            .iter()
            .find(|row| row.url.trim_end_matches('/') == target)
    }

    pub(super) fn find_agent_modes(self, target_url: &str) -> Option<&'a AgentModes> {
        if target_url.is_empty() {
            return None;
        }
        let target = target_url.trim_end_matches('/');
        self.0
            .agent_modes
            .iter()
            .find(|row| row.url.trim_end_matches('/') == target)
    }
}
