use super::Preview;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::{On, Query};
use vmux_ecs::UiEvent;

use crate::{ArgsPatch, GalleryConfigureRequest, GalleryPresetRequest};

pub(super) struct PreviewArgsPlugin;

impl Plugin for PreviewArgsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(configure).add_observer(preset);
    }
}

pub(super) struct ArgsValidator<'a>(pub(super) &'a ArgsPatch);

impl ArgsValidator<'_> {
    pub(super) fn is_valid(&self) -> bool {
        let args = self.0;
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

fn configure(event: On<UiEvent<GalleryConfigureRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision || !ArgsValidator(&event.payload.args).is_valid()
    {
        return;
    }
    let current = std::mem::take(&mut *preview);
    *preview = Preview::from((current, &event.payload.args));
    preview.interaction_count = preview.interaction_count.saturating_add(1);
    preview.last_event = "GalleryConfigureRequest".into();
}

fn preset(event: On<UiEvent<GalleryPresetRequest>>, mut previews: Query<&mut Preview>) {
    let Ok(mut preview) = previews.get_mut(event.page) else {
        return;
    };
    if preview.revision != event.payload.revision {
        return;
    }
    let definition = preview.story.definition();
    let Some(selected) = definition.presets.get(event.payload.index) else {
        return;
    };
    if !ArgsValidator(&selected.args).is_valid() {
        return;
    }
    let story = preview.story;
    let reset = Preview::from((std::mem::take(&mut *preview), story));
    *preview = Preview::from((reset, &selected.args));
    preview.interaction_count = preview.interaction_count.saturating_add(1);
    preview.last_event = "GalleryPresetRequest".into();
}
