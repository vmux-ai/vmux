use std::marker::PhantomData;
use std::mem;

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{Component, IntoScheduleConfigs, MessageWriter, Query, Single, With};
use preview::PreviewPlugin;
use vmux_ecs::page::{HostedUiPlugin, PageHydrationPlugin};
use vmux_ecs::{
    PageHydration, PageHydrationCompleted, PageHydrationSet, PageHydrationState, UiIpcEventPlugin,
    UiState,
};
use vmux_manifest::manifest::ManifestPlugin;

use crate::{
    ArgsPatch, GalleryAgentRequest, GalleryAttachRequest, GalleryBranchRequest,
    GalleryCheckedRequest, GalleryChoiceRequest, GalleryClickRequest, GalleryConfigureRequest,
    GalleryCursorRequest, GalleryDialogRequest, GalleryDisabledRequest, GalleryEffortRequest,
    GalleryIconFilterRequest, GalleryIconSizeRequest, GalleryMenuRequest, GalleryModelRequest,
    GalleryPasteRequest, GalleryPermissionRequest, GalleryPresetRequest, GalleryProgressRequest,
    GalleryProjectRequest, GalleryRemoveAttachmentRequest, GalleryResetRequest,
    GallerySidebarFilterRequest, GalleryStatusRequest, GalleryStopRequest, GallerySubmitRequest,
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
            ManifestPlugin::new(crate::Feature::MANIFEST),
            HostedUiPlugin::<Preview>::new(Self::manifest()),
            PageHydrationPlugin::<GalleryPlugin>::from((
                Self::manifest().url,
                Self::manifest().owns_subtree,
            )),
            UiIpcEventPlugin::<(
                GalleryDisabledRequest,
                GalleryTextRequest,
                GalleryCheckedRequest,
                GalleryChoiceRequest,
                GalleryDialogRequest,
                GalleryProgressRequest,
                GalleryClickRequest,
                GalleryResetRequest,
            )>::default(),
            UiIpcEventPlugin::<(
                GalleryMenuRequest,
                GalleryCursorRequest,
                GalleryAgentRequest,
                GalleryModelRequest,
                GalleryEffortRequest,
                GalleryPermissionRequest,
                GalleryProjectRequest,
                GalleryBranchRequest,
            )>::default(),
            UiIpcEventPlugin::<(
                GallerySubmitRequest,
                GalleryStopRequest,
                GalleryAttachRequest,
                GalleryRemoveAttachmentRequest,
                GalleryPasteRequest,
                GalleryStatusRequest,
                GalleryConfigureRequest,
                GalleryPresetRequest,
            )>::default(),
            UiIpcEventPlugin::<(
                GallerySidebarFilterRequest,
                GalleryIconFilterRequest,
                GalleryIconSizeRequest,
            )>::default(),
            PreviewPlugin,
        ));
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::GalleryPage::plugin());
        app.add_systems(Update, hydrate.in_set(PageHydrationSet::Hydrate));
    }
}

fn hydrate(
    previews: Query<(), With<Preview>>,
    mut hydration: Single<&mut PageHydration<GalleryPlugin>>,
    mut completed: MessageWriter<PageHydrationCompleted<GalleryPlugin>>,
) {
    match hydration.state {
        PageHydrationState::Dormant if !previews.is_empty() => {
            hydration.state = PageHydrationState::Active;
        }
        PageHydrationState::Hydrating => {
            completed.write(PageHydrationCompleted {
                marker: PhantomData,
            });
        }
        _ => {}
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
    pub(super) sidebar_filter: String,
    pub(super) icon_filter: String,
    pub(super) icon_size: u16,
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
            sidebar_filter: String::new(),
            icon_filter: String::new(),
            icon_size: 24,
        }
    }
}

impl From<(Preview, &ArgsPatch)> for Preview {
    fn from((mut preview, args): (Preview, &ArgsPatch)) -> Self {
        if let Some(value) = args.disabled {
            preview.disabled = value;
            if value {
                preview.menu.clear();
            }
        }
        if let Some(value) = args.checked {
            preview.checked = value;
        }
        if let Some(value) = &args.text {
            preview.text = value.chars().take(4096).collect();
        }
        if let Some(value) = args.dialog_open {
            preview.dialog_open = value;
        }
        if let Some(value) = args.progress {
            preview.progress = value.clamp(0.0, 100.0);
        }
        if let Some(value) = &args.menu {
            preview.menu = value.clone();
        }
        if let Some(value) = args.cursor {
            preview.cursor = value;
        }
        if let Some(value) = &args.agent {
            preview.agent = value.clone();
        }
        if let Some(value) = &args.model {
            preview.model = value.clone();
        }
        if let Some(value) = &args.effort {
            preview.effort = value.clone();
        }
        if let Some(value) = &args.permission {
            preview.permission = value.clone();
        }
        if let Some(value) = &args.project {
            preview.project = value.clone();
        }
        if let Some(value) = &args.branch {
            preview.branch = value.clone();
        }
        if let Some(value) = args.running {
            preview.running = value;
        }
        if let Some(value) = args.has_attachment {
            preview.has_attachment = value;
        }
        if let Some(value) = &args.status {
            preview.status = value.clone();
        }
        if let Some(value) = &args.choice {
            preview.choice = value.clone();
        }
        if let Some(value) = &args.button_variant {
            preview.button_variant = value.clone();
        }
        if let Some(value) = &args.button_size {
            preview.button_size = value.clone();
        }
        preview
    }
}

impl From<(Preview, Story)> for Preview {
    fn from((mut previous, story): (Preview, Story)) -> Self {
        let next = Self {
            story,
            revision: previous.revision.wrapping_add(1),
            sidebar_filter: mem::take(&mut previous.sidebar_filter),
            ..Self::default()
        };
        Self::from((next, &StoryDefinition::from(story).defaults))
    }
}
