use std::mem;

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{Add, Changed, EntityEvent, IntoScheduleConfigs, On, Or, Populated, Query};
use vmux_ecs::PageMetadata;

use super::args::PreviewArgsPlugin;
use super::interaction::PreviewInteractionPlugin;
use super::{GalleryStage, Preview};
use crate::{Examples, Snapshot, Story, StoryDefinition};

pub(super) struct PreviewPlugin;

impl Plugin for PreviewPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((PreviewInteractionPlugin, PreviewArgsPlugin))
            .add_observer(initialize)
            .add_systems(Update, sync.in_set(GalleryStage::Route))
            .add_systems(Update, project.in_set(GalleryStage::Project));
    }
}

impl From<(&Preview, &str)> for Snapshot {
    fn from((preview, url): (&Preview, &str)) -> Self {
        let current = StoryDefinition::from(preview.story);
        Snapshot {
            url: url.to_string(),
            examples: Examples::from(preview),
            story: preview.story,
            disabled: preview.disabled,
            text: preview.text.clone(),
            checked: preview.checked,
            choice: preview.choice.clone(),
            dialog_open: preview.dialog_open,
            progress: preview.progress,
            interaction_count: preview.interaction_count,
            last_event: preview.last_event.clone(),
            revision: preview.revision,
            menu: preview.menu.clone(),
            cursor: preview.cursor,
            agent: preview.agent.clone(),
            model: preview.model.clone(),
            effort: preview.effort.clone(),
            permission: preview.permission.clone(),
            project: preview.project.clone(),
            branch: preview.branch.clone(),
            running: preview.running,
            has_attachment: preview.has_attachment,
            status: preview.status.clone(),
            submitted: preview.submitted.clone(),
            presets: current.presets,
            button_variant: preview.button_variant.clone(),
            button_size: preview.button_size.clone(),
            sidebar_filter: preview.sidebar_filter.clone(),
            icon_filter: preview.icon_filter.clone(),
            icon_size: preview.icon_size,
        }
    }
}

fn initialize(event: On<Add<Preview>>, mut previews: Query<(&PageMetadata, &mut Preview)>) {
    let Ok((metadata, mut preview)) = previews.get_mut(event.event_target()) else {
        return;
    };
    let story = Story::try_from(metadata.url.as_str()).unwrap_or(Story::Button);
    *preview = Preview::from((mem::take(&mut *preview), story));
}

fn sync(mut previews: Populated<(&PageMetadata, &mut Preview), Changed<PageMetadata>>) {
    for (metadata, mut preview) in &mut previews {
        let story = Story::try_from(metadata.url.as_str()).unwrap_or(Story::Button);
        if preview.story != story {
            *preview = Preview::from((mem::take(&mut *preview), story));
        }
    }
}

fn project(
    mut previews: Populated<
        (&Preview, Option<&PageMetadata>, &mut Snapshot),
        Or<(Changed<Preview>, Changed<PageMetadata>)>,
    >,
) {
    for (preview, metadata, mut snapshot) in &mut previews {
        let url = metadata.map_or_else(
            || String::from(preview.story),
            |metadata| metadata.url.clone(),
        );
        let next = Snapshot::from((preview, url.as_str()));
        if *snapshot != next {
            *snapshot = next;
        }
    }
}
