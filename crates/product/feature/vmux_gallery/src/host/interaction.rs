use super::{Preview, PreviewMutation};
use bevy::prelude::{App, On, Plugin, Query};
use bevy_cef::prelude::UiInput;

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

fn disable(event: On<UiInput<GalleryDisabledRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    preview.disabled = event.payload.disabled;
    if preview.disabled {
        preview.menu.clear();
    }
}

fn edit(event: On<UiInput<GalleryTextRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !PreviewMutation::accepts(&preview, event.payload.revision) {
        return;
    }
    preview.text = event.payload.text.chars().take(4096).collect();
    PreviewMutation::record(&mut preview, "GalleryTextRequest");
}

fn check(event: On<UiInput<GalleryCheckedRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !PreviewMutation::accepts(&preview, event.payload.revision) {
        return;
    }
    preview.checked = event.payload.checked;
    PreviewMutation::record(&mut preview, "GalleryCheckedRequest");
}

fn choose(event: On<UiInput<GalleryChoiceRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !PreviewMutation::accepts(&preview, event.payload.revision) {
        return;
    }
    if !matches!(
        event.payload.choice.as_str(),
        "one" | "two" | "three" | "list" | "grid"
    ) {
        return;
    }
    preview.choice = event.payload.choice.clone();
    PreviewMutation::record(&mut preview, "GalleryChoiceRequest");
}

fn open(event: On<UiInput<GalleryDialogRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if preview.revision != event.payload.revision || (preview.disabled && event.payload.open) {
        return;
    }
    preview.dialog_open = event.payload.open;
    PreviewMutation::record(&mut preview, "GalleryDialogRequest");
}

fn progress(event: On<UiInput<GalleryProgressRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if preview.revision != event.payload.revision
        || preview.disabled
        || !event.payload.value.is_finite()
    {
        return;
    }
    preview.progress = event.payload.value.clamp(0.0, 100.0);
    PreviewMutation::record(&mut preview, "GalleryProgressRequest");
}

fn click(event: On<UiInput<GalleryClickRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !PreviewMutation::accepts(&preview, event.payload.revision) {
        return;
    }
    PreviewMutation::record(
        &mut preview,
        &format!(
            "GalleryClickRequest: {}",
            event.payload.label.chars().take(64).collect::<String>()
        ),
    );
}

fn reset(event: On<UiInput<GalleryResetRequest>>, mut previews: PreviewMutation) {
    let Ok(mut preview) = previews.previews.get_mut(event.webview) else {
        return;
    };
    let story = preview.story;
    PreviewMutation::reset(&mut preview, story);
}

fn menu(event: On<UiInput<GalleryMenuRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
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

fn cursor(event: On<UiInput<GalleryCursorRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !PreviewMutation::accepts(&preview, event.payload.revision) || event.payload.cursor > 16 {
        return;
    }
    preview.cursor = event.payload.cursor;
}

fn agent(event: On<UiInput<GalleryAgentRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !PreviewMutation::accepts(&preview, event.payload.revision)
        || !matches!(event.payload.value.as_str(), "codex" | "claude")
    {
        return;
    }
    preview.agent = event.payload.value.clone();
    preview.menu.clear();
    PreviewMutation::record(&mut preview, "GalleryAgentRequest");
}

fn model(event: On<UiInput<GalleryModelRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !PreviewMutation::accepts(&preview, event.payload.revision)
        || !matches!(event.payload.value.as_str(), "balanced" | "fast")
    {
        return;
    }
    preview.model = event.payload.value.clone();
    preview.menu.clear();
    PreviewMutation::record(&mut preview, "GalleryModelRequest");
}

fn effort(event: On<UiInput<GalleryEffortRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !PreviewMutation::accepts(&preview, event.payload.revision)
        || !matches!(event.payload.value.as_str(), "" | "low" | "medium" | "high")
    {
        return;
    }
    preview.effort = event.payload.value.clone();
    preview.menu.clear();
    PreviewMutation::record(&mut preview, "GalleryEffortRequest");
}

fn permission(event: On<UiInput<GalleryPermissionRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !PreviewMutation::accepts(&preview, event.payload.revision)
        || !matches!(event.payload.value.as_str(), "default" | "plan")
    {
        return;
    }
    preview.permission = event.payload.value.clone();
    preview.menu.clear();
    PreviewMutation::record(&mut preview, "GalleryPermissionRequest");
}

fn project(event: On<UiInput<GalleryProjectRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !PreviewMutation::accepts(&preview, event.payload.revision)
        || !matches!(
            event.payload.value.as_str(),
            "/example/vmux" | "/example/library"
        )
    {
        return;
    }
    preview.project = event.payload.value.clone();
    preview.menu.clear();
    PreviewMutation::record(&mut preview, "GalleryProjectRequest");
}

fn branch(event: On<UiInput<GalleryBranchRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !PreviewMutation::accepts(&preview, event.payload.revision)
        || !matches!(event.payload.value.as_str(), "main" | "feature/ui")
    {
        return;
    }
    preview.branch = event.payload.value.clone();
    preview.menu.clear();
    PreviewMutation::record(&mut preview, "GalleryBranchRequest");
}

fn submit(event: On<UiInput<GallerySubmitRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !PreviewMutation::accepts(&preview, event.payload.revision)
        || preview.running
        || preview.text.trim().is_empty()
    {
        return;
    }
    preview.submitted = preview.text.clone();
    preview.text.clear();
    preview.running = true;
    preview.status = "streaming".into();
    PreviewMutation::record(&mut preview, "GallerySubmitRequest");
}

fn stop(event: On<UiInput<GalleryStopRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !PreviewMutation::accepts(&preview, event.payload.revision) || !preview.running {
        return;
    }
    preview.running = false;
    preview.status = "idle".into();
    PreviewMutation::record(&mut preview, "GalleryStopRequest");
}

fn attach(event: On<UiInput<GalleryAttachRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !PreviewMutation::accepts(&preview, event.payload.revision) {
        return;
    }
    preview.has_attachment = true;
    PreviewMutation::record(&mut preview, "GalleryAttachRequest");
}

fn remove_attachment(
    event: On<UiInput<GalleryRemoveAttachmentRequest>>,
    mut previews: Query<&mut Preview>,
) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !PreviewMutation::accepts(&preview, event.payload.revision)
        || event.payload.index != 0
        || !preview.has_attachment
    {
        return;
    }
    preview.has_attachment = false;
    PreviewMutation::record(&mut preview, "GalleryRemoveAttachmentRequest");
}

fn paste(event: On<UiInput<GalleryPasteRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !PreviewMutation::accepts(&preview, event.payload.revision) {
        return;
    }
    preview.text = "Example clipboard content".into();
    PreviewMutation::record(&mut preview, "GalleryPasteRequest");
}

fn status(event: On<UiInput<GalleryStatusRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !PreviewMutation::accepts(&preview, event.payload.revision)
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
    event: On<UiInput<GallerySidebarFilterRequest>>,
    mut previews: Query<&mut Preview>,
) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    preview.sidebar_filter = event.payload.filter.chars().take(256).collect();
}

fn icon_filter(event: On<UiInput<GalleryIconFilterRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    preview.icon_filter = event.payload.filter.chars().take(256).collect();
}

fn icon_size(event: On<UiInput<GalleryIconSizeRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    preview.icon_size = event.payload.size.clamp(16, 48);
}
