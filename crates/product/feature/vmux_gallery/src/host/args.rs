use super::Preview;
use bevy::prelude::{App, On, Plugin, Query};
use bevy_cef::prelude::UiInput;

use crate::{ArgsPatch, GalleryConfigureRequest, GalleryPresetRequest};

pub(super) struct PreviewArgsPlugin;

impl Plugin for PreviewArgsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(configure).add_observer(preset);
    }
}

impl Preview {
    pub(super) fn allows_args(&self, args: &ArgsPatch) -> bool {
        if args.progress.is_some_and(|value| !value.is_finite())
            || args.cursor.is_some_and(|value| value > 16)
        {
            return false;
        }
        for (value, allowed) in [
            (
                args.choice.as_deref(),
                &["one", "two", "three", "list", "grid"][..],
            ),
            (
                args.button_variant.as_deref(),
                &[
                    "all",
                    "primary",
                    "secondary",
                    "destructive",
                    "outline",
                    "ghost",
                ][..],
            ),
            (
                args.button_size.as_deref(),
                &["all", "xs", "sm", "md", "icon", "block"][..],
            ),
            (args.agent.as_deref(), &["codex", "claude"][..]),
            (args.model.as_deref(), &["balanced", "fast"][..]),
            (args.effort.as_deref(), &["", "low", "medium", "high"][..]),
            (args.permission.as_deref(), &["default", "plan"][..]),
            (
                args.project.as_deref(),
                &["/example/vmux", "/example/library"][..],
            ),
            (args.branch.as_deref(), &["main", "feature/ui"][..]),
            (
                args.status.as_deref(),
                &[
                    "idle",
                    "streaming",
                    "awaiting",
                    "installing",
                    "errored",
                    "in_use",
                ][..],
            ),
            (
                args.menu.as_deref(),
                &[
                    "",
                    "agent",
                    "model",
                    "effort",
                    "permission",
                    "project",
                    "branch",
                    "dropdown",
                    "dropdown-selector",
                    "breadcrumb",
                    "prompt",
                    "prompt-flat",
                    "mcp",
                    "project-select",
                    "manager-search",
                ][..],
            ),
        ] {
            if value.is_some_and(|value| !allowed.contains(&value)) {
                return false;
            }
        }
        true
    }
}

fn configure(event: On<UiInput<GalleryConfigureRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if preview.revision != event.payload.revision || !preview.allows_args(&event.payload.args) {
        return;
    }
    preview.apply_args(&event.payload.args);
    preview.record("GalleryConfigureRequest");
}

fn preset(event: On<UiInput<GalleryPresetRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.webview) else {
        return;
    };
    if preview.revision != event.payload.revision {
        return;
    }
    let definition = preview.definition();
    let Some(selected) = definition.presets.get(event.payload.index) else {
        return;
    };
    if !preview.allows_args(&selected.args) {
        return;
    }
    let story = preview.story;
    preview.reset(story);
    preview.apply_args(&selected.args);
    preview.record("GalleryPresetRequest");
}
