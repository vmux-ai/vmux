use super::super::{PaletteDraftInput, PaletteOpen};
use crate::CommandPaletteSurface;
use vmux_api::chat::SlashCommandEntry;
use vmux_api::command_bar::{CommandBarPicker, PaletteMode};
use vmux_api::open_target::OpenTarget;
use vmux_path::NavigationText;
use vmux_ui::i18n::translate;

pub(crate) struct PaletteOpenMode<'a>(pub(crate) &'a PaletteOpen);

impl PaletteOpenMode<'_> {
    pub(crate) fn opens_at_end(url: &str, asserted: Option<&CommandBarPicker>) -> bool {
        if asserted.is_none() && url.trim() == "@" {
            return true;
        }
        let prefix = match Self::mode_for(url, asserted.cloned(), &[]) {
            PaletteMode::Ex => ":",
            PaletteMode::Command => ">",
            PaletteMode::Path | PaletteMode::Slash => "/",
            PaletteMode::Search | PaletteMode::Url | PaletteMode::Picking(_) => "",
        };
        !prefix.is_empty() && url == prefix
    }

    pub(crate) fn parse_ex_line(query: &str) -> Option<String> {
        let body = query.strip_prefix(':')?.trim();
        (!body.is_empty()).then(|| body.to_string())
    }

    pub(super) fn mode(&self, query: &str) -> PaletteMode {
        Self::mode_for(
            query,
            self.0.0.picker.clone(),
            &self.0.0.prompt_context.slash_commands,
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
        let Some((name, _)) = PaletteDraftRules::slash_token(query) else {
            return false;
        };
        let lowered = name.to_lowercase();
        slash_commands
            .iter()
            .any(|command| command.command.name().starts_with(&lowered))
    }

    pub(super) fn placeholder(&self, mode: &PaletteMode, surface: CommandPaletteSurface) -> String {
        if matches!(mode, PaletteMode::Picking(_)) {
            return self.0.0.picker_placeholder.clone();
        }
        if matches!(mode, PaletteMode::Ex) {
            return translate("command-ex-placeholder");
        }
        match surface {
            CommandPaletteSurface::Start => translate("command-search-ask"),
            CommandPaletteSurface::Modal => {
                if matches!(self.0.0.target, Some(OpenTarget::InNewStack)) {
                    translate("command-new-tab-placeholder")
                } else {
                    translate("command-placeholder")
                }
            }
        }
    }
}

pub(crate) struct PaletteDraftRules<'a>(#[allow(dead_code)] &'a PaletteDraftInput);

impl PaletteDraftRules<'_> {
    pub(crate) fn only_files(input: &str) -> bool {
        input.trim_start().starts_with('@')
    }

    pub(crate) fn parse_completion_query(input: &str) -> Option<String> {
        if !Self::only_files(input) {
            return None;
        }
        let trimmed = input.trim().strip_prefix('@')?.trim_start();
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

    pub(super) fn names_a_file(value: &str) -> bool {
        for term in value.split_whitespace() {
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

    pub(super) fn slash_token(input: &str) -> Option<(&str, &str)> {
        let rest = input.trim_start().strip_prefix('/')?;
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

    pub(crate) fn is_prompt(input: &str) -> bool {
        let query = input.trim();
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
        input: &str,
        open_target: Option<OpenTarget>,
        navigating: bool,
    ) -> bool {
        let query = input.trim();
        matches!(open_target, Some(OpenTarget::InPlace))
            && !navigating
            && !query.is_empty()
            && !query.starts_with('@')
            && !input.trim_start().starts_with('>')
            && NavigationText::new(query).looks_like_url()
    }
}
