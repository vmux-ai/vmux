use super::Preview;
use bevy::prelude::{App, On, Plugin, Query};
use bevy_cef::prelude::UiInput;

use crate::{
    ArgsPatch, GalleryAgentRequest, GalleryAttachRequest, GalleryBranchRequest,
    GalleryCheckedRequest, GalleryChoiceRequest, GalleryClickRequest, GalleryCursorRequest,
    GalleryDialogRequest, GalleryDisabledRequest, GalleryEffortRequest, GalleryMenuRequest,
    GalleryModelRequest, GalleryPasteRequest, GalleryPermissionRequest, GalleryProgressRequest,
    GalleryProjectRequest, GalleryRemoveAttachmentRequest, GalleryResetRequest,
    GalleryStatusRequest, GalleryStopRequest, GallerySubmitRequest, GalleryTextRequest,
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
            .add_observer(status);
    }
}

pub(super) fn apply_args(preview: &mut Preview, args: &ArgsPatch) {
    if let Some(value) = args.disabled {
        preview.disabled = value;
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
    if !super::preview_accepts(&preview, event.payload.revision) {
        return;
    }
    preview.text = event.payload.text.chars().take(4096).collect();
    super::record_preview(&mut preview, "GalleryTextRequest");
}

fn check(event: On<UiInput<GalleryCheckedRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !super::preview_accepts(&preview, event.payload.revision) {
        return;
    }
    preview.checked = event.payload.checked;
    super::record_preview(&mut preview, "GalleryCheckedRequest");
}

fn choose(event: On<UiInput<GalleryChoiceRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !super::preview_accepts(&preview, event.payload.revision) {
        return;
    }
    if !matches!(
        event.payload.choice.as_str(),
        "one" | "two" | "three" | "list" | "grid"
    ) {
        return;
    }
    preview.choice = event.payload.choice.clone();
    super::record_preview(&mut preview, "GalleryChoiceRequest");
}

fn open(event: On<UiInput<GalleryDialogRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if preview.revision != event.payload.revision || (preview.disabled && event.payload.open) {
        return;
    }
    preview.dialog_open = event.payload.open;
    super::record_preview(&mut preview, "GalleryDialogRequest");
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
    super::record_preview(&mut preview, "GalleryProgressRequest");
}

fn click(event: On<UiInput<GalleryClickRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !super::preview_accepts(&preview, event.payload.revision) {
        return;
    }
    super::record_preview(
        &mut preview,
        &format!(
            "GalleryClickRequest: {}",
            event.payload.label.chars().take(64).collect::<String>()
        ),
    );
}

fn reset(event: On<UiInput<GalleryResetRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    let story = preview.story;
    super::reset_preview(&mut preview, story);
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
    if !super::preview_accepts(&preview, event.payload.revision) || event.payload.cursor > 16 {
        return;
    }
    preview.cursor = event.payload.cursor;
}

fn agent(event: On<UiInput<GalleryAgentRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !super::preview_accepts(&preview, event.payload.revision)
        || !matches!(event.payload.value.as_str(), "codex" | "claude")
    {
        return;
    }
    preview.agent = event.payload.value.clone();
    preview.menu.clear();
    super::record_preview(&mut preview, "GalleryAgentRequest");
}

fn model(event: On<UiInput<GalleryModelRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !super::preview_accepts(&preview, event.payload.revision)
        || !matches!(event.payload.value.as_str(), "balanced" | "fast")
    {
        return;
    }
    preview.model = event.payload.value.clone();
    preview.menu.clear();
    super::record_preview(&mut preview, "GalleryModelRequest");
}

fn effort(event: On<UiInput<GalleryEffortRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !super::preview_accepts(&preview, event.payload.revision)
        || !matches!(event.payload.value.as_str(), "" | "low" | "medium" | "high")
    {
        return;
    }
    preview.effort = event.payload.value.clone();
    preview.menu.clear();
    super::record_preview(&mut preview, "GalleryEffortRequest");
}

fn permission(event: On<UiInput<GalleryPermissionRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !super::preview_accepts(&preview, event.payload.revision)
        || !matches!(event.payload.value.as_str(), "default" | "plan")
    {
        return;
    }
    preview.permission = event.payload.value.clone();
    preview.menu.clear();
    super::record_preview(&mut preview, "GalleryPermissionRequest");
}

fn project(event: On<UiInput<GalleryProjectRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !super::preview_accepts(&preview, event.payload.revision)
        || !matches!(
            event.payload.value.as_str(),
            "/example/vmux" | "/example/library"
        )
    {
        return;
    }
    preview.project = event.payload.value.clone();
    preview.menu.clear();
    super::record_preview(&mut preview, "GalleryProjectRequest");
}

fn branch(event: On<UiInput<GalleryBranchRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !super::preview_accepts(&preview, event.payload.revision)
        || !matches!(event.payload.value.as_str(), "main" | "feature/ui")
    {
        return;
    }
    preview.branch = event.payload.value.clone();
    preview.menu.clear();
    super::record_preview(&mut preview, "GalleryBranchRequest");
}

fn submit(event: On<UiInput<GallerySubmitRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !super::preview_accepts(&preview, event.payload.revision)
        || preview.running
        || preview.text.trim().is_empty()
    {
        return;
    }
    preview.submitted = preview.text.clone();
    preview.text.clear();
    preview.running = true;
    preview.status = "streaming".into();
    super::record_preview(&mut preview, "GallerySubmitRequest");
}

fn stop(event: On<UiInput<GalleryStopRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !super::preview_accepts(&preview, event.payload.revision) || !preview.running {
        return;
    }
    preview.running = false;
    preview.status = "idle".into();
    super::record_preview(&mut preview, "GalleryStopRequest");
}

fn attach(event: On<UiInput<GalleryAttachRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !super::preview_accepts(&preview, event.payload.revision) {
        return;
    }
    preview.has_attachment = true;
    super::record_preview(&mut preview, "GalleryAttachRequest");
}

fn remove_attachment(
    event: On<UiInput<GalleryRemoveAttachmentRequest>>,
    mut previews: Query<&mut Preview>,
) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !super::preview_accepts(&preview, event.payload.revision)
        || event.payload.index != 0
        || !preview.has_attachment
    {
        return;
    }
    preview.has_attachment = false;
    super::record_preview(&mut preview, "GalleryRemoveAttachmentRequest");
}

fn paste(event: On<UiInput<GalleryPasteRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !super::preview_accepts(&preview, event.payload.revision) {
        return;
    }
    preview.text = "Example clipboard content".into();
    super::record_preview(&mut preview, "GalleryPasteRequest");
}

fn status(event: On<UiInput<GalleryStatusRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if !super::preview_accepts(&preview, event.payload.revision)
        || !matches!(
            event.payload.status.as_str(),
            "idle" | "streaming" | "awaiting" | "installing" | "errored" | "in_use"
        )
    {
        return;
    }
    preview.status = event.payload.status.clone();
}
