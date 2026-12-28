use super::Preview;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::{On, Query};
use std::mem;
use vmux_ecs::UiEvent;

use crate::{
    GalleryAgentRequest, GalleryAttachRequest, GalleryBranchRequest, GalleryCheckedRequest,
    GalleryChoiceRequest, GalleryClickRequest, GalleryCursorRequest, GalleryDialogRequest,
    GalleryDisabledRequest, GalleryEffortRequest, GalleryIconFilterRequest, GalleryIconSizeRequest,
    GalleryMenuRequest, GalleryModelRequest, GalleryPasteRequest, GalleryPermissionRequest,
    GalleryProgressRequest, GalleryProjectRequest, GalleryRemoveAttachmentRequest,
    GalleryResetRequest, GallerySidebarFilterRequest, GalleryStatusRequest, GalleryStopRequest,
    GallerySubmitRequest, GalleryTextRequest,
};

pub(super) struct PreviewInteractionPlugin;

impl Plugin for PreviewInteractionPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(disable)
            .add_observer(edit)
            .add_observer(check)
            .add_observer(choose)
            .add_observer(open)
            .add_observer(progress)
            .add_observer(click)
            .add_observer(reset)
            .add_observer(menu)
            .add_observer(cursor)
            .add_observer(agent)
            .add_observer(model)
            .add_observer(effort)
            .add_observer(permission)
            .add_observer(project)
            .add_observer(branch)
            .add_observer(submit)
            .add_observer(stop)
            .add_observer(attach)
            .add_observer(remove_attachment)
            .add_observer(paste)
            .add_observer(status)
            .add_observer(sidebar_filter)
            .add_observer(icon_filter)
            .add_observer(icon_size);
    }
}

fn disable(event: On<UiEvent<GalleryDisabledRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    preview.disabled = event.payload.disabled;
    if preview.disabled {
        preview.menu.clear();
    }
}

fn edit(event: On<UiEvent<GalleryTextRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision || preview.disabled {
        return;
    }
    preview.text = event.payload.text.chars().take(4096).collect();
    preview.interaction_count = preview.interaction_count.saturating_add(1);
    preview.last_event = "GalleryTextRequest".into();
}

fn check(event: On<UiEvent<GalleryCheckedRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision || preview.disabled {
        return;
    }
    preview.checked = event.payload.checked;
    preview.interaction_count = preview.interaction_count.saturating_add(1);
    preview.last_event = "GalleryCheckedRequest".into();
}

fn choose(event: On<UiEvent<GalleryChoiceRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision || preview.disabled {
        return;
    }
    if !matches!(
        event.payload.choice.as_str(),
        "one" | "two" | "three" | "list" | "grid"
    ) {
        return;
    }
    preview.choice = event.payload.choice.clone();
    preview.interaction_count = preview.interaction_count.saturating_add(1);
    preview.last_event = "GalleryChoiceRequest".into();
}

fn open(event: On<UiEvent<GalleryDialogRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision || (preview.disabled && event.payload.open) {
        return;
    }
    preview.dialog_open = event.payload.open;
    preview.interaction_count = preview.interaction_count.saturating_add(1);
    preview.last_event = "GalleryDialogRequest".into();
}

fn progress(event: On<UiEvent<GalleryProgressRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision
        || preview.disabled
        || !event.payload.value.is_finite()
    {
        return;
    }
    preview.progress = event.payload.value.clamp(0.0, 100.0);
    preview.interaction_count = preview.interaction_count.saturating_add(1);
    preview.last_event = "GalleryProgressRequest".into();
}

fn click(event: On<UiEvent<GalleryClickRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision || preview.disabled {
        return;
    }
    preview.interaction_count = preview.interaction_count.saturating_add(1);
    preview.last_event = format!(
        "GalleryClickRequest: {}",
        event.payload.label.chars().take(64).collect::<String>()
    );
}

fn reset(event: On<UiEvent<GalleryResetRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    let story = preview.story;
    *preview = Preview::from((mem::take(&mut *preview), story));
}

fn menu(event: On<UiEvent<GalleryMenuRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision
        || (preview.disabled && !event.payload.menu.is_empty())
    {
        return;
    }
    if !matches!(
        event.payload.menu.as_str(),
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
        return;
    }
    preview.menu = event.payload.menu.clone();
    preview.cursor = 0;
}

fn cursor(event: On<UiEvent<GalleryCursorRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision || preview.disabled || event.payload.cursor > 16 {
        return;
    }
    preview.cursor = event.payload.cursor;
}

fn agent(event: On<UiEvent<GalleryAgentRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision
        || preview.disabled
        || !matches!(event.payload.value.as_str(), "codex" | "claude")
    {
        return;
    }
    preview.agent = event.payload.value.clone();
    preview.menu.clear();
    preview.interaction_count = preview.interaction_count.saturating_add(1);
    preview.last_event = "GalleryAgentRequest".into();
}

fn model(event: On<UiEvent<GalleryModelRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision
        || preview.disabled
        || !matches!(event.payload.value.as_str(), "balanced" | "fast")
    {
        return;
    }
    preview.model = event.payload.value.clone();
    preview.menu.clear();
    preview.interaction_count = preview.interaction_count.saturating_add(1);
    preview.last_event = "GalleryModelRequest".into();
}

fn effort(event: On<UiEvent<GalleryEffortRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision
        || preview.disabled
        || !matches!(event.payload.value.as_str(), "" | "low" | "medium" | "high")
    {
        return;
    }
    preview.effort = event.payload.value.clone();
    preview.menu.clear();
    preview.interaction_count = preview.interaction_count.saturating_add(1);
    preview.last_event = "GalleryEffortRequest".into();
}

fn permission(event: On<UiEvent<GalleryPermissionRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision
        || preview.disabled
        || !matches!(event.payload.value.as_str(), "default" | "plan")
    {
        return;
    }
    preview.permission = event.payload.value.clone();
    preview.menu.clear();
    preview.interaction_count = preview.interaction_count.saturating_add(1);
    preview.last_event = "GalleryPermissionRequest".into();
}

fn project(event: On<UiEvent<GalleryProjectRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision
        || preview.disabled
        || !matches!(
            event.payload.value.as_str(),
            "/example/vmux" | "/example/library"
        )
    {
        return;
    }
    preview.project = event.payload.value.clone();
    preview.menu.clear();
    preview.interaction_count = preview.interaction_count.saturating_add(1);
    preview.last_event = "GalleryProjectRequest".into();
}

fn branch(event: On<UiEvent<GalleryBranchRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision
        || preview.disabled
        || !matches!(event.payload.value.as_str(), "main" | "feature/ui")
    {
        return;
    }
    preview.branch = event.payload.value.clone();
    preview.menu.clear();
    preview.interaction_count = preview.interaction_count.saturating_add(1);
    preview.last_event = "GalleryBranchRequest".into();
}

fn submit(event: On<UiEvent<GallerySubmitRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision
        || preview.disabled
        || preview.running
        || preview.text.trim().is_empty()
    {
        return;
    }
    preview.submitted = preview.text.clone();
    preview.text.clear();
    preview.running = true;
    preview.status = "streaming".into();
    preview.interaction_count = preview.interaction_count.saturating_add(1);
    preview.last_event = "GallerySubmitRequest".into();
}

fn stop(event: On<UiEvent<GalleryStopRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision || preview.disabled || !preview.running {
        return;
    }
    preview.running = false;
    preview.status = "idle".into();
    preview.interaction_count = preview.interaction_count.saturating_add(1);
    preview.last_event = "GalleryStopRequest".into();
}

fn attach(event: On<UiEvent<GalleryAttachRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision || preview.disabled {
        return;
    }
    preview.has_attachment = true;
    preview.interaction_count = preview.interaction_count.saturating_add(1);
    preview.last_event = "GalleryAttachRequest".into();
}

fn remove_attachment(
    event: On<UiEvent<GalleryRemoveAttachmentRequest>>,
    mut previews: Query<&mut Preview>,
) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision
        || preview.disabled
        || event.payload.index != 0
        || !preview.has_attachment
    {
        return;
    }
    preview.has_attachment = false;
    preview.interaction_count = preview.interaction_count.saturating_add(1);
    preview.last_event = "GalleryRemoveAttachmentRequest".into();
}

fn paste(event: On<UiEvent<GalleryPasteRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision || preview.disabled {
        return;
    }
    preview.text = "Example clipboard content".into();
    preview.interaction_count = preview.interaction_count.saturating_add(1);
    preview.last_event = "GalleryPasteRequest".into();
}

fn status(event: On<UiEvent<GalleryStatusRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision
        || preview.disabled
        || !matches!(
            event.payload.status.as_str(),
            "idle" | "streaming" | "awaiting" | "installing" | "errored" | "in_use"
        )
    {
        return;
    }
    preview.status = event.payload.status.clone();
}

fn sidebar_filter(
    event: On<UiEvent<GallerySidebarFilterRequest>>,
    mut previews: Query<&mut Preview>,
) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    preview.sidebar_filter = event.payload.filter.chars().take(256).collect();
}

fn icon_filter(event: On<UiEvent<GalleryIconFilterRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    preview.icon_filter = event.payload.filter.chars().take(256).collect();
}

fn icon_size(event: On<UiEvent<GalleryIconSizeRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    preview.icon_size = event.payload.size.clamp(16, 48);
}
