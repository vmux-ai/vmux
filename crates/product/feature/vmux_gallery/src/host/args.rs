use super::{Preview, PreviewMutation};
use bevy::ecs::system::SystemParam;
use bevy::prelude::{App, On, Plugin, Query};
use bevy_cef::prelude::UiInput;

use crate::{ArgsPatch, GalleryConfigureRequest, GalleryPresetRequest};

pub(super) struct PreviewArgsPlugin;

impl Plugin for PreviewArgsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(configure).add_observer(preset);
    }
}

#[derive(SystemParam)]
pub(super) struct ArgsAccess<'w, 's> {
    previews: Query<'w, 's, &'static mut Preview>,
}

impl ArgsAccess<'_, '_> {
    pub(super) fn allows_args(args: &ArgsPatch) -> bool {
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

fn configure(event: On<UiInput<GalleryConfigureRequest>>, mut access: ArgsAccess) {
    let Ok(mut preview) = access.previews.get_mut(event.webview) else {
        return;
    };
    if preview.revision != event.payload.revision || !ArgsAccess::allows_args(&event.payload.args) {
        return;
    }
    PreviewMutation::apply_args(&mut preview, &event.payload.args);
    PreviewMutation::record(&mut preview, "GalleryConfigureRequest");
}

fn preset(event: On<UiInput<GalleryPresetRequest>>, mut access: ArgsAccess) {
    let Ok(mut preview) = access.previews.get_mut(event.webview) else {
        return;
    };
    if preview.revision != event.payload.revision {
        return;
    }
    let definition = PreviewMutation::definition(preview.story);
    let Some(selected) = definition.presets.get(event.payload.index) else {
        return;
    };
    if !ArgsAccess::allows_args(&selected.args) {
        return;
    }
    let story = preview.story;
    PreviewMutation::reset(&mut preview, story);
    PreviewMutation::apply_args(&mut preview, &selected.args);
    PreviewMutation::record(&mut preview, "GalleryPresetRequest");
}
