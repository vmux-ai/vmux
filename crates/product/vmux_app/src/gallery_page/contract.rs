use vmux_api::BuiltinIcon;
use vmux_api::address::{AddressCrumb, AddressIntent, AddressOption, PageAddress};
use vmux_gallery::{ArgsPatch, Examples, Snapshot, Story, StoryDefinition, StoryPreset};

#[vmux_api::ui_state(Default)]
pub struct GalleryUiState {
    pub address: PageAddress,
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

impl From<&Snapshot> for GalleryUiState {
    fn from(snapshot: &Snapshot) -> Self {
        let current = StoryDefinition::from(snapshot.story);
        let mut options = Vec::new();
        for story in Story::ALL {
            let entry = StoryDefinition::from(story);
            if entry.category != current.category {
                continue;
            }
            options.push(AddressOption {
                label: entry.title,
                intent: Some(AddressIntent::Navigate {
                    url: format!("vmux://ui/{}", entry.id),
                }),
                ..Default::default()
            });
        }
        let url = if snapshot.url.starts_with("vmux://") {
            snapshot.url.clone()
        } else {
            format!("vmux://ui/{}", current.id)
        };
        let address = PageAddress {
            url,
            current: AddressOption {
                label_key: "gallery-title".into(),
                icon: Some(BuiltinIcon::Layers),
                intent: Some(AddressIntent::Navigate {
                    url: "vmux://ui/".into(),
                }),
                ..Default::default()
            },
            fixed: vec![
                AddressCrumb {
                    entry: AddressOption {
                        label_key: current.category,
                        ..Default::default()
                    },
                    options,
                    ..Default::default()
                },
                AddressCrumb {
                    entry: AddressOption {
                        label: current.title,
                        label_key: if snapshot.story == Story::Icon {
                            "gallery-all-icons".into()
                        } else {
                            String::new()
                        },
                        intent: Some(AddressIntent::Navigate {
                            url: format!("vmux://ui/{}", current.id),
                        }),
                        ..Default::default()
                    },
                    active: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        Self {
            address,
            examples: snapshot.examples.clone(),
            story: snapshot.story,
            disabled: snapshot.disabled,
            text: snapshot.text.clone(),
            checked: snapshot.checked,
            choice: snapshot.choice.clone(),
            dialog_open: snapshot.dialog_open,
            progress: snapshot.progress,
            interaction_count: snapshot.interaction_count,
            last_event: snapshot.last_event.clone(),
            revision: snapshot.revision,
            menu: snapshot.menu.clone(),
            cursor: snapshot.cursor,
            agent: snapshot.agent.clone(),
            model: snapshot.model.clone(),
            effort: snapshot.effort.clone(),
            permission: snapshot.permission.clone(),
            project: snapshot.project.clone(),
            branch: snapshot.branch.clone(),
            running: snapshot.running,
            has_attachment: snapshot.has_attachment,
            status: snapshot.status.clone(),
            submitted: snapshot.submitted.clone(),
            presets: snapshot.presets.clone(),
            button_variant: snapshot.button_variant.clone(),
            button_size: snapshot.button_size.clone(),
            sidebar_filter: snapshot.sidebar_filter.clone(),
            icon_filter: snapshot.icon_filter.clone(),
            icon_size: snapshot.icon_size,
        }
    }
}

impl From<&GalleryUiState> for Snapshot {
    fn from(state: &GalleryUiState) -> Self {
        Self {
            url: state.address.url.clone(),
            examples: state.examples.clone(),
            story: state.story,
            disabled: state.disabled,
            text: state.text.clone(),
            checked: state.checked,
            choice: state.choice.clone(),
            dialog_open: state.dialog_open,
            progress: state.progress,
            interaction_count: state.interaction_count,
            last_event: state.last_event.clone(),
            revision: state.revision,
            menu: state.menu.clone(),
            cursor: state.cursor,
            agent: state.agent.clone(),
            model: state.model.clone(),
            effort: state.effort.clone(),
            permission: state.permission.clone(),
            project: state.project.clone(),
            branch: state.branch.clone(),
            running: state.running,
            has_attachment: state.has_attachment,
            status: state.status.clone(),
            submitted: state.submitted.clone(),
            presets: state.presets.clone(),
            button_variant: state.button_variant.clone(),
            button_size: state.button_size.clone(),
            sidebar_filter: state.sidebar_filter.clone(),
            icon_filter: state.icon_filter.clone(),
            icon_size: state.icon_size,
        }
    }
}

#[vmux_api::ui_event]
pub struct GalleryDisabledRequest {
    pub disabled: bool,
}

#[vmux_api::ui_event]
pub struct GalleryTextRequest {
    pub revision: u64,
    pub text: String,
}

#[vmux_api::ui_event]
pub struct GalleryCheckedRequest {
    pub revision: u64,
    pub checked: bool,
}

#[vmux_api::ui_event]
pub struct GalleryChoiceRequest {
    pub revision: u64,
    pub choice: String,
}

#[vmux_api::ui_event]
pub struct GalleryDialogRequest {
    pub revision: u64,
    pub open: bool,
}

#[vmux_api::ui_event]
pub struct GalleryProgressRequest {
    pub revision: u64,
    pub value: f64,
}

#[vmux_api::ui_event]
pub struct GalleryClickRequest {
    pub revision: u64,
    pub label: String,
}

#[vmux_api::ui_event]
pub struct GalleryResetRequest;

#[vmux_api::ui_event]
pub struct GalleryMenuRequest {
    pub revision: u64,
    pub menu: String,
}

#[vmux_api::ui_event]
pub struct GalleryCursorRequest {
    pub revision: u64,
    pub cursor: usize,
}

#[vmux_api::ui_event]
pub struct GalleryAgentRequest {
    pub revision: u64,
    pub value: String,
}

#[vmux_api::ui_event]
pub struct GalleryModelRequest {
    pub revision: u64,
    pub value: String,
}

#[vmux_api::ui_event]
pub struct GalleryEffortRequest {
    pub revision: u64,
    pub value: String,
}

#[vmux_api::ui_event]
pub struct GalleryPermissionRequest {
    pub revision: u64,
    pub value: String,
}

#[vmux_api::ui_event]
pub struct GalleryProjectRequest {
    pub revision: u64,
    pub value: String,
}

#[vmux_api::ui_event]
pub struct GalleryBranchRequest {
    pub revision: u64,
    pub value: String,
}

#[vmux_api::ui_event]
pub struct GallerySubmitRequest {
    pub revision: u64,
}

#[vmux_api::ui_event]
pub struct GalleryStopRequest {
    pub revision: u64,
}

#[vmux_api::ui_event]
pub struct GalleryAttachRequest {
    pub revision: u64,
}

#[vmux_api::ui_event]
pub struct GalleryRemoveAttachmentRequest {
    pub revision: u64,
    pub index: usize,
}

#[vmux_api::ui_event]
pub struct GalleryPasteRequest {
    pub revision: u64,
}

#[vmux_api::ui_event]
pub struct GalleryStatusRequest {
    pub revision: u64,
    pub status: String,
}

#[vmux_api::ui_event]
pub struct GalleryConfigureRequest {
    pub revision: u64,
    pub args: ArgsPatch,
}

#[vmux_api::ui_event]
pub struct GalleryPresetRequest {
    pub revision: u64,
    pub index: usize,
}

#[vmux_api::ui_event]
pub struct GallerySidebarFilterRequest {
    pub filter: String,
}

#[vmux_api::ui_event]
pub struct GalleryIconFilterRequest {
    pub filter: String,
}

#[vmux_api::ui_event]
pub struct GalleryIconSizeRequest {
    pub size: u16,
}
