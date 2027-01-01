use std::mem;

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{IntoScheduleConfigs, PopulatedMessageReader, Query};

use super::{GalleryStage, Preview};
use crate::{ArgsPatch, ConfigureRequest, PresetRequest, StoryDefinition};

pub(super) struct PreviewArgsPlugin;

impl Plugin for PreviewArgsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (configure, preset).chain().in_set(GalleryStage::Configure),
        );
    }
}

impl TryFrom<&ArgsPatch> for () {
    type Error = ();

    fn try_from(args: &ArgsPatch) -> Result<Self, Self::Error> {
        if args.progress.is_some_and(|value| !value.is_finite())
            || args.cursor.is_some_and(|value| value > 16)
        {
            return Err(());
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
                return Err(());
            }
        }
        Ok(())
    }
}

fn configure(
    mut requests: PopulatedMessageReader<ConfigureRequest>,
    mut previews: Query<&mut Preview>,
) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision || <()>::try_from(&request.args).is_err() {
            continue;
        }
        let current = mem::take(&mut *preview);
        *preview = Preview::from((current, &request.args));
        preview.interaction_count = preview.interaction_count.saturating_add(1);
        preview.last_event = "GalleryConfigureRequest".into();
    }
}

fn preset(mut requests: PopulatedMessageReader<PresetRequest>, mut previews: Query<&mut Preview>) {
    for request in requests.read() {
        let Ok(mut preview) = previews.get_mut(request.target) else {
            continue;
        };
        if preview.revision != request.revision {
            continue;
        }
        let definition = StoryDefinition::from(preview.story);
        let Some(selected) = definition.presets.get(request.index) else {
            continue;
        };
        if <()>::try_from(&selected.args).is_err() {
            continue;
        }
        let story = preview.story;
        let reset = Preview::from((mem::take(&mut *preview), story));
        *preview = Preview::from((reset, &selected.args));
        preview.interaction_count = preview.interaction_count.saturating_add(1);
        preview.last_event = "GalleryPresetRequest".into();
    }
}
