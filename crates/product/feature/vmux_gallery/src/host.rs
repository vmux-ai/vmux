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

pub(super) fn reset_preview(preview: &mut Preview, story: Story) {
    let revision = preview.revision.wrapping_add(1);
    *preview = Preview::default();
    preview.story = story;
    preview.revision = revision;
    let defaults = preview_definition(preview).defaults;
    interaction::apply_args(preview, &defaults);
}

pub(super) fn record_preview(preview: &mut Preview, event: &str) {
    preview.interaction_count = preview.interaction_count.saturating_add(1);
    preview.last_event = event.to_string();
}

pub(super) fn preview_definition(preview: &Preview) -> StoryDefinition {
    ron::from_str(preview.story.metadata_source())
        .expect("compiled story metadata must decode to typed args")
}

pub(super) fn preview_accepts(preview: &Preview, revision: u64) -> bool {
    preview.revision == revision && !preview.disabled
}

pub(super) fn project_preview(preview: &Preview, url: &str) -> GalleryUiState {
    GalleryUiState {
        address: preview::preview_address(preview, url),
        examples: examples::preview_examples(preview),
        story: preview.story,
        disabled: preview.disabled,
        text: preview.text.clone(),
        checked: preview.checked,
        choice: preview.choice.clone(),
        dialog_open: preview.dialog_open,
        progress: preview.progress,
        interaction_count: preview.interaction_count,
        last_event: preview.last_event.clone(),
        revision: preview.revision,
        menu: preview.menu.clone(),
        cursor: preview.cursor,
        agent: preview.agent.clone(),
        model: preview.model.clone(),
        effort: preview.effort.clone(),
        permission: preview.permission.clone(),
        project: preview.project.clone(),
        branch: preview.branch.clone(),
        running: preview.running,
        has_attachment: preview.has_attachment,
        status: preview.status.clone(),
        submitted: preview.submitted.clone(),
        presets: preview_definition(preview).presets,
        button_variant: preview.button_variant.clone(),
        button_size: preview.button_size.clone(),
    }
}
