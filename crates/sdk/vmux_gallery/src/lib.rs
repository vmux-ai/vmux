#[cfg(feature = "host")]
use bevy_ecs::prelude::{Component, Entity, Message};
#[cfg(feature = "ui")]
pub(crate) use catalog::RegisteredStory;
pub use catalog::Story;
#[cfg(feature = "host")]
pub use host::{GalleryPlugin, Preview};
use rkyv::{Archive, Deserialize as RkyvDeserialize, Serialize as RkyvSerialize};
use serde::{Deserialize, Serialize};
use vmux_api::FileDirEntry;
use vmux_api::command_bar::CommandPaletteAgent;
use vmux_api::mcp::McpServersUiState;
use vmux_api::prompt_media::{PromptComposerAttachment, PromptMediaOption};
use vmux_api::protocol::AcpModeOption;
use vmux_api::session::ModelOptionEntry;
use vmux_api::space::{ProjectBranch, ProjectRow};
#[cfg(feature = "ui")]
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

mod catalog;
#[cfg(feature = "host")]
mod host;
#[cfg(feature = "ui")]
pub mod ui;

#[cfg_attr(feature = "host", derive(Component))]
#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub struct Snapshot {
    pub url: String,
    pub examples: Examples,
    pub story: Story,
    pub disabled: bool,
    pub text: String,
    pub checked: bool,
    pub choice: String,
    pub dialog_open: bool,
    pub progress: f64,
    pub interaction_count: u64,
    pub last_event: String,
    pub revision: u64,
    pub menu: String,
    pub cursor: usize,
    pub agent: String,
    pub model: String,
    pub effort: String,
    pub permission: String,
    pub project: String,
    pub branch: String,
    pub running: bool,
    pub has_attachment: bool,
    pub status: String,
    pub submitted: String,
    pub presets: Vec<StoryPreset>,
    pub button_variant: String,
    pub button_size: String,
    pub sidebar_filter: String,
    pub icon_filter: String,
    pub icon_size: u16,
}

#[vmux_api::contract(Default)]
pub struct Examples {
    pub files: Vec<FileDirEntry>,
    pub agents: Vec<CommandPaletteAgent>,
    pub models: Vec<ModelOptionEntry>,
    pub modes: Vec<AcpModeOption>,
    pub projects: Vec<ProjectRow>,
    pub branches: Vec<ProjectBranch>,
    pub media: Vec<PromptMediaOption>,
    pub attachments: Vec<PromptComposerAttachment>,
    pub mcp: McpServersUiState,
}

#[cfg(feature = "ui")]
impl From<&Examples> for Examples {
    fn from(source: &Examples) -> Self {
        let mut examples = source.clone();
        for model in &mut examples.models {
            let key = match model.id.as_str() {
                "balanced" => "gallery-model-balanced",
                "fast" => "gallery-model-fast",
                _ => continue,
            };
            model.name = translate(key);
            model.description = translate_with(
                "gallery-model-description",
                &[("id", TranslationValue::String(&model.id))],
            );
        }
        for mode in &mut examples.modes {
            let key = match mode.id.as_str() {
                "default" => "gallery-preset-default",
                "plan" => "gallery-mode-plan",
                _ => continue,
            };
            mode.name = translate(key);
            mode.description = Some(translate_with(
                "gallery-mode-description",
                &[("id", TranslationValue::String(&mode.id))],
            ));
        }
        examples
    }
}

#[vmux_api::contract(Default)]
pub struct ArgsPatch {
    pub choice: Option<String>,
    pub button_variant: Option<String>,
    pub button_size: Option<String>,
    pub disabled: Option<bool>,
    pub checked: Option<bool>,
    pub text: Option<String>,
    pub dialog_open: Option<bool>,
    pub progress: Option<f64>,
    pub menu: Option<String>,
    pub cursor: Option<usize>,
    pub agent: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission: Option<String>,
    pub project: Option<String>,
    pub branch: Option<String>,
    pub running: Option<bool>,
    pub has_attachment: Option<bool>,
    pub status: Option<String>,
}

#[vmux_api::contract(Default)]
pub struct StoryPreset {
    pub name: String,
    pub args: ArgsPatch,
}

#[cfg(any(feature = "ui", test))]
impl From<&StoryPreset> for String {
    fn from(preset: &StoryPreset) -> Self {
        let mut key = String::from("gallery-preset-");
        for (index, character) in preset.name.chars().enumerate() {
            if character.is_ascii_uppercase() {
                if index > 0 {
                    key.push('-');
                }
                key.push(character.to_ascii_lowercase());
            } else {
                key.push(character);
            }
        }
        key
    }
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoryDefinition {
    pub id: String,
    pub title: String,
    pub category: String,
    pub components: Vec<String>,
    pub controls: Vec<String>,
    pub defaults: ArgsPatch,
    pub presets: Vec<StoryPreset>,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisabledRequest {
    pub target: Entity,
    pub disabled: bool,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TextRequest {
    pub target: Entity,
    pub revision: u64,
    pub text: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckedRequest {
    pub target: Entity,
    pub revision: u64,
    pub checked: bool,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ChoiceRequest {
    pub target: Entity,
    pub revision: u64,
    pub choice: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogRequest {
    pub target: Entity,
    pub revision: u64,
    pub open: bool,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct ProgressRequest {
    pub target: Entity,
    pub revision: u64,
    pub value: f64,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ClickRequest {
    pub target: Entity,
    pub revision: u64,
    pub label: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResetRequest {
    pub target: Entity,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct MenuRequest {
    pub target: Entity,
    pub revision: u64,
    pub menu: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorRequest {
    pub target: Entity,
    pub revision: u64,
    pub cursor: usize,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct AgentRequest {
    pub target: Entity,
    pub revision: u64,
    pub value: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ModelRequest {
    pub target: Entity,
    pub revision: u64,
    pub value: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct EffortRequest {
    pub target: Entity,
    pub revision: u64,
    pub value: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PermissionRequest {
    pub target: Entity,
    pub revision: u64,
    pub value: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ProjectRequest {
    pub target: Entity,
    pub revision: u64,
    pub value: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct BranchRequest {
    pub target: Entity,
    pub revision: u64,
    pub value: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubmitRequest {
    pub target: Entity,
    pub revision: u64,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct StopRequest {
    pub target: Entity,
    pub revision: u64,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttachRequest {
    pub target: Entity,
    pub revision: u64,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemoveAttachmentRequest {
    pub target: Entity,
    pub revision: u64,
    pub index: usize,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PasteRequest {
    pub target: Entity,
    pub revision: u64,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct StatusRequest {
    pub target: Entity,
    pub revision: u64,
    pub status: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq)]
pub struct ConfigureRequest {
    pub target: Entity,
    pub revision: u64,
    pub args: ArgsPatch,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresetRequest {
    pub target: Entity,
    pub revision: u64,
    pub index: usize,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SidebarFilterRequest {
    pub target: Entity,
    pub filter: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct IconFilterRequest {
    pub target: Entity,
    pub filter: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct IconSizeRequest {
    pub target: Entity,
    pub size: u16,
}

#[cfg(test)]
mod tests {
    use super::*;
    use fluent_syntax::{ast::Entry, parser};
    use ron::Options;
    use ron::extensions::Extensions;
    use std::collections::HashSet;

    #[test]
    fn every_story_preset_has_a_bundled_display_label() {
        let resource = parser::parse(include_str!("../../vmux_i18n/locales/en-US.ftl"))
            .expect("valid bundled Fluent catalog");
        let mut messages = HashSet::new();
        for entry in resource.body {
            if let Entry::Message(message) = entry {
                messages.insert(message.id.name);
            }
        }
        for story in Story::ALL {
            let definition = StoryDefinition::from(story);
            for preset in definition.presets {
                assert!(
                    messages.contains(String::from(&preset).as_str()),
                    "missing display label for {} / {}",
                    definition.title,
                    preset.name,
                );
            }
        }
    }

    #[test]
    fn every_story_definition_has_unique_id_valid_category_and_unique_presets() {
        let mut ids = HashSet::new();
        for (index, story) in Story::ALL.into_iter().enumerate() {
            assert_eq!(story as usize, index);
            let definition: StoryDefinition = Options::default()
                .with_default_extension(Extensions::IMPLICIT_SOME)
                .from_str(<&str>::from(story))
                .expect("compiled story metadata must decode");
            assert!(!definition.id.trim().is_empty(), "{story:?}");
            assert!(
                ids.insert(definition.id.clone()),
                "duplicate story ID: {}",
                definition.id
            );
            assert!(
                Story::CATEGORIES.contains(&definition.category.as_str()),
                "unknown category for {}: {}",
                definition.title,
                definition.category
            );
            let mut preset_names = HashSet::new();
            for preset in &definition.presets {
                assert!(!preset.name.trim().is_empty(), "{}", definition.title);
                assert!(
                    preset_names.insert(preset.name.as_str()),
                    "duplicate preset {} in {}",
                    preset.name,
                    definition.title
                );
            }
        }
    }
}
