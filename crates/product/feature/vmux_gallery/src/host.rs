use bevy::prelude::{App, Component, Plugin};
use bevy_cef::prelude::UiEventPlugin;
use preview::PreviewPlugin;
use vmux_ecs::UiState;
use vmux_feature::manifest::FeaturePlugin;
use vmux_layout::hosted_page::HostedUiPlugin;

use crate::{
    GalleryAgentRequest, GalleryAttachRequest, GalleryBranchRequest, GalleryCheckedRequest,
    GalleryChoiceRequest, GalleryClickRequest, GalleryConfigureRequest, GalleryCursorRequest,
    GalleryDialogRequest, GalleryDisabledRequest, GalleryEffortRequest, GalleryMenuRequest,
    GalleryModelRequest, GalleryPasteRequest, GalleryPermissionRequest, GalleryPresetRequest,
    GalleryProgressRequest, GalleryProjectRequest, GalleryRemoveAttachmentRequest,
    GalleryResetRequest, GalleryStatusRequest, GalleryStopRequest, GallerySubmitRequest,
    GalleryTextRequest, GalleryUiState, Story, StoryDefinition,
};

mod args;
mod examples;
mod interaction;
mod preview;
#[cfg(test)]
mod tests;

#[vmux_page::page]
pub struct GalleryPlugin;

impl Plugin for GalleryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::<crate::Feature>::default(),
            HostedUiPlugin::<Preview>::new(Self::manifest()),
            UiEventPlugin::<(
                GalleryDisabledRequest,
                GalleryTextRequest,
                GalleryCheckedRequest,
                GalleryChoiceRequest,
                GalleryDialogRequest,
                GalleryProgressRequest,
                GalleryClickRequest,
                GalleryResetRequest,
            )>::default(),
            UiEventPlugin::<(
                GalleryMenuRequest,
                GalleryCursorRequest,
                GalleryAgentRequest,
                GalleryModelRequest,
                GalleryEffortRequest,
                GalleryPermissionRequest,
                GalleryProjectRequest,
                GalleryBranchRequest,
            )>::default(),
            UiEventPlugin::<(
                GallerySubmitRequest,
                GalleryStopRequest,
                GalleryAttachRequest,
                GalleryRemoveAttachmentRequest,
                GalleryPasteRequest,
                GalleryStatusRequest,
                GalleryConfigureRequest,
                GalleryPresetRequest,
            )>::default(),
            PreviewPlugin,
        ));
        #[cfg(ui)]
        app.add_plugins(crate::ui::GalleryPage::plugin());
    }
}

#[derive(Component)]
#[require(UiState<GalleryUiState>)]
pub(super) struct Preview {
    pub(super) story: Story,
    pub(super) disabled: bool,
    pub(super) text: String,
    pub(super) checked: bool,
    pub(super) choice: String,
    pub(super) dialog_open: bool,
    pub(super) progress: f64,
    pub(super) interaction_count: u64,
    pub(super) last_event: String,
    pub(super) revision: u64,
    pub(super) menu: String,
    pub(super) cursor: usize,
    pub(super) agent: String,
    pub(super) model: String,
    pub(super) effort: String,
    pub(super) permission: String,
    pub(super) project: String,
    pub(super) branch: String,
    pub(super) running: bool,
    pub(super) has_attachment: bool,
    pub(super) status: String,
    pub(super) submitted: String,
    pub(super) button_variant: String,
    pub(super) button_size: String,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            story: Story::Button,
            disabled: false,
            text: String::new(),
            checked: false,
            choice: "one".to_string(),
            dialog_open: false,
            progress: 40.0,
            interaction_count: 0,
            last_event: String::new(),
            revision: 0,
            menu: String::new(),
            cursor: 0,
            agent: "codex".into(),
            model: "balanced".into(),
            effort: "medium".into(),
            permission: "default".into(),
            project: "/example/vmux".into(),
            branch: "main".into(),
            running: false,
            has_attachment: false,
            status: "idle".into(),
            submitted: String::new(),
            button_variant: "all".into(),
            button_size: "all".into(),
        }
    }
}

impl Preview {
    pub(super) fn reset(&mut self, story: Story) {
        let revision = self.revision.wrapping_add(1);
        *self = Self::default();
        self.story = story;
        self.revision = revision;
        let defaults = self.definition().defaults;
        self.apply_args(&defaults);
    }

    pub(super) fn record(&mut self, event: &str) {
        self.interaction_count = self.interaction_count.saturating_add(1);
        self.last_event = event.to_string();
    }

    pub(super) fn definition(&self) -> StoryDefinition {
        ron::from_str(self.story.metadata_source())
            .expect("compiled story metadata must decode to typed args")
    }

    pub(super) fn accepts(&self, revision: u64) -> bool {
        self.revision == revision && !self.disabled
    }

    pub(super) fn project(&self, url: &str) -> GalleryUiState {
        GalleryUiState {
            address: self.address(url),
            examples: self.examples(),
            story: self.story,
            disabled: self.disabled,
            text: self.text.clone(),
            checked: self.checked,
            choice: self.choice.clone(),
            dialog_open: self.dialog_open,
            progress: self.progress,
            interaction_count: self.interaction_count,
            last_event: self.last_event.clone(),
            revision: self.revision,
            menu: self.menu.clone(),
            cursor: self.cursor,
            agent: self.agent.clone(),
            model: self.model.clone(),
            effort: self.effort.clone(),
            permission: self.permission.clone(),
            project: self.project.clone(),
            branch: self.branch.clone(),
            running: self.running,
            has_attachment: self.has_attachment,
            status: self.status.clone(),
            submitted: self.submitted.clone(),
            presets: self.definition().presets,
            button_variant: self.button_variant.clone(),
            button_size: self.button_size.clone(),
        }
    }
}
