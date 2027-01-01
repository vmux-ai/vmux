use std::mem;

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{IntoScheduleConfigs, PopulatedMessageReader, Query};

use super::{GalleryStage, Preview};
use crate::{
    AgentRequest, AttachRequest, BranchRequest, CheckedRequest, ChoiceRequest, ClickRequest,
    CursorRequest, DialogRequest, DisabledRequest, EffortRequest, IconFilterRequest,
    IconSizeRequest, MenuRequest, ModelRequest, PasteRequest, PermissionRequest, ProgressRequest,
    ProjectRequest, RemoveAttachmentRequest, ResetRequest, SidebarFilterRequest, StatusRequest,
    StopRequest, SubmitRequest, TextRequest,
};

pub(super) struct PreviewInteractionPlugin;

impl Plugin for PreviewInteractionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (disable, reset).chain().in_set(GalleryStage::Configure),
        )
        .add_systems(
            Update,
            (
                edit, check, choose, open, progress, click, menu, cursor, agent, model, effort,
            )
                .in_set(GalleryStage::Interact),
        )
        .add_systems(
            Update,
            (
                permission,
                project,
                branch,
                attach,
                remove_attachment,
                paste,
                status,
                sidebar_filter,
                icon_filter,
                icon_size,
            )
                .in_set(GalleryStage::Interact),
        )
        .add_systems(Update, (submit, stop).chain().in_set(GalleryStage::Submit));
    }
}

fn disable(
    mut requests: PopulatedMessageReader<DisabledRequest>,
    mut previews: Query<&mut Preview>,
) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        preview.disabled = request.disabled;
        if preview.disabled {
            preview.menu.clear();
        }
    }
}

fn edit(mut requests: PopulatedMessageReader<TextRequest>, mut previews: Query<&mut Preview>) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision || preview.disabled {
            continue;
        }
        preview.text = request.text.chars().take(4096).collect();
        preview.interaction_count = preview.interaction_count.saturating_add(1);
        preview.last_event = "GalleryTextRequest".into();
    }
}

fn check(mut requests: PopulatedMessageReader<CheckedRequest>, mut previews: Query<&mut Preview>) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision || preview.disabled {
            continue;
        }
        preview.checked = request.checked;
        preview.interaction_count = preview.interaction_count.saturating_add(1);
        preview.last_event = "GalleryCheckedRequest".into();
    }
}

fn choose(mut requests: PopulatedMessageReader<ChoiceRequest>, mut previews: Query<&mut Preview>) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision
            || preview.disabled
            || !matches!(
                request.choice.as_str(),
                "one" | "two" | "three" | "list" | "grid"
            )
        {
            continue;
        }
        preview.choice = request.choice.clone();
        preview.interaction_count = preview.interaction_count.saturating_add(1);
        preview.last_event = "GalleryChoiceRequest".into();
    }
}

fn open(mut requests: PopulatedMessageReader<DialogRequest>, mut previews: Query<&mut Preview>) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision || (preview.disabled && request.open) {
            continue;
        }
        preview.dialog_open = request.open;
        preview.interaction_count = preview.interaction_count.saturating_add(1);
        preview.last_event = "GalleryDialogRequest".into();
    }
}

fn progress(
    mut requests: PopulatedMessageReader<ProgressRequest>,
    mut previews: Query<&mut Preview>,
) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision || preview.disabled || !request.value.is_finite() {
            continue;
        }
        preview.progress = request.value.clamp(0.0, 100.0);
        preview.interaction_count = preview.interaction_count.saturating_add(1);
        preview.last_event = "GalleryProgressRequest".into();
    }
}

fn click(mut requests: PopulatedMessageReader<ClickRequest>, mut previews: Query<&mut Preview>) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision || preview.disabled {
            continue;
        }
        preview.interaction_count = preview.interaction_count.saturating_add(1);
        preview.last_event = format!(
            "GalleryClickRequest: {}",
            request.label.chars().take(64).collect::<String>()
        );
    }
}

fn reset(mut requests: PopulatedMessageReader<ResetRequest>, mut previews: Query<&mut Preview>) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        let story = preview.story;
        *preview = Preview::from((mem::take(&mut *preview), story));
    }
}

fn menu(mut requests: PopulatedMessageReader<MenuRequest>, mut previews: Query<&mut Preview>) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision || (preview.disabled && !request.menu.is_empty()) {
            continue;
        }
        if !matches!(
            request.menu.as_str(),
            "" | "agent"
                | "model"
                | "effort"
                | "permission"
                | "project"
                | "branch"
                | "dropdown"
                | "dropdown-selector"
                | "breadcrumb"
                | "prompt"
                | "prompt-flat"
                | "mcp"
                | "project-select"
                | "manager-search"
                | "edit-0"
                | "edit-1"
                | "edit-2"
        ) {
            continue;
        }
        preview.menu = request.menu.clone();
        preview.cursor = 0;
    }
}

fn cursor(mut requests: PopulatedMessageReader<CursorRequest>, mut previews: Query<&mut Preview>) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision || preview.disabled || request.cursor > 16 {
            continue;
        }
        preview.cursor = request.cursor;
    }
}

fn agent(mut requests: PopulatedMessageReader<AgentRequest>, mut previews: Query<&mut Preview>) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision
            || preview.disabled
            || !matches!(request.value.as_str(), "codex" | "claude")
        {
            continue;
        }
        preview.agent = request.value.clone();
        preview.menu.clear();
        preview.interaction_count = preview.interaction_count.saturating_add(1);
        preview.last_event = "GalleryAgentRequest".into();
    }
}

fn model(mut requests: PopulatedMessageReader<ModelRequest>, mut previews: Query<&mut Preview>) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision
            || preview.disabled
            || !matches!(request.value.as_str(), "balanced" | "fast")
        {
            continue;
        }
        preview.model = request.value.clone();
        preview.menu.clear();
        preview.interaction_count = preview.interaction_count.saturating_add(1);
        preview.last_event = "GalleryModelRequest".into();
    }
}

fn effort(mut requests: PopulatedMessageReader<EffortRequest>, mut previews: Query<&mut Preview>) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision
            || preview.disabled
            || !matches!(request.value.as_str(), "" | "low" | "medium" | "high")
        {
            continue;
        }
        preview.effort = request.value.clone();
        preview.menu.clear();
        preview.interaction_count = preview.interaction_count.saturating_add(1);
        preview.last_event = "GalleryEffortRequest".into();
    }
}

fn permission(
    mut requests: PopulatedMessageReader<PermissionRequest>,
    mut previews: Query<&mut Preview>,
) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision
            || preview.disabled
            || !matches!(request.value.as_str(), "default" | "plan")
        {
            continue;
        }
        preview.permission = request.value.clone();
        preview.menu.clear();
        preview.interaction_count = preview.interaction_count.saturating_add(1);
        preview.last_event = "GalleryPermissionRequest".into();
    }
}

fn project(
    mut requests: PopulatedMessageReader<ProjectRequest>,
    mut previews: Query<&mut Preview>,
) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision
            || preview.disabled
            || !matches!(request.value.as_str(), "/example/vmux" | "/example/library")
        {
            continue;
        }
        preview.project = request.value.clone();
        preview.menu.clear();
        preview.interaction_count = preview.interaction_count.saturating_add(1);
        preview.last_event = "GalleryProjectRequest".into();
    }
}

fn branch(mut requests: PopulatedMessageReader<BranchRequest>, mut previews: Query<&mut Preview>) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision
            || preview.disabled
            || !matches!(request.value.as_str(), "main" | "feature/ui")
        {
            continue;
        }
        preview.branch = request.value.clone();
        preview.menu.clear();
        preview.interaction_count = preview.interaction_count.saturating_add(1);
        preview.last_event = "GalleryBranchRequest".into();
    }
}

fn submit(mut requests: PopulatedMessageReader<SubmitRequest>, mut previews: Query<&mut Preview>) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision
            || preview.disabled
            || preview.running
            || preview.text.trim().is_empty()
        {
            continue;
        }
        preview.submitted = preview.text.clone();
        preview.text.clear();
        preview.running = true;
        preview.status = "streaming".into();
        preview.interaction_count = preview.interaction_count.saturating_add(1);
        preview.last_event = "GallerySubmitRequest".into();
    }
}

fn stop(mut requests: PopulatedMessageReader<StopRequest>, mut previews: Query<&mut Preview>) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision || preview.disabled || !preview.running {
            continue;
        }
        preview.running = false;
        preview.status = "idle".into();
        preview.interaction_count = preview.interaction_count.saturating_add(1);
        preview.last_event = "GalleryStopRequest".into();
    }
}

fn attach(mut requests: PopulatedMessageReader<AttachRequest>, mut previews: Query<&mut Preview>) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision || preview.disabled {
            continue;
        }
        preview.has_attachment = true;
        preview.interaction_count = preview.interaction_count.saturating_add(1);
        preview.last_event = "GalleryAttachRequest".into();
    }
}

fn remove_attachment(
    mut requests: PopulatedMessageReader<RemoveAttachmentRequest>,
    mut previews: Query<&mut Preview>,
) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision
            || preview.disabled
            || request.index != 0
            || !preview.has_attachment
        {
            continue;
        }
        preview.has_attachment = false;
        preview.interaction_count = preview.interaction_count.saturating_add(1);
        preview.last_event = "GalleryRemoveAttachmentRequest".into();
    }
}

fn paste(mut requests: PopulatedMessageReader<PasteRequest>, mut previews: Query<&mut Preview>) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision || preview.disabled {
            continue;
        }
        preview.text = "Example clipboard content".into();
        preview.interaction_count = preview.interaction_count.saturating_add(1);
        preview.last_event = "GalleryPasteRequest".into();
    }
}

fn status(mut requests: PopulatedMessageReader<StatusRequest>, mut previews: Query<&mut Preview>) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision
            || preview.disabled
            || !matches!(
                request.status.as_str(),
                "idle" | "streaming" | "awaiting" | "installing" | "errored" | "in_use"
            )
        {
            continue;
        }
        preview.status = request.status.clone();
    }
}

fn sidebar_filter(
    mut requests: PopulatedMessageReader<SidebarFilterRequest>,
    mut previews: Query<&mut Preview>,
) {
    for request in requests.read() {
        if let Ok(mut preview) = previews.get_mut(request.target) {
            preview.sidebar_filter = request.filter.chars().take(256).collect();
        }
    }
}

fn icon_filter(
    mut requests: PopulatedMessageReader<IconFilterRequest>,
    mut previews: Query<&mut Preview>,
) {
    for request in requests.read() {
        if let Ok(mut preview) = previews.get_mut(request.target) {
            preview.icon_filter = request.filter.chars().take(256).collect();
        }
    }
}

fn icon_size(
    mut requests: PopulatedMessageReader<IconSizeRequest>,
    mut previews: Query<&mut Preview>,
) {
    for request in requests.read() {
        if let Ok(mut preview) = previews.get_mut(request.target) {
            preview.icon_size = request.size.clamp(16, 48);
        }
    }
}
