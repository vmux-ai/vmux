use super::args::PreviewArgsPlugin;
use super::interaction::PreviewInteractionPlugin;
use super::{GalleryPlugin, Preview};
use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Add, Changed, Commands, Entity, EntityEvent, IntoScheduleConfigs, On, Or, Populated, Query,
};
use std::mem;
use vmux_api::BuiltinIcon;
use vmux_api::address::{AddressCrumb, AddressIntent, AddressOption, PageAddress};
use vmux_ecs::{PageMetadata, UiIpcSet, UiStatePlugin, UiStateWrite};

use crate::{Examples, GalleryUiState, Story, StoryDefinition};

pub(super) struct PreviewPlugin;

impl Plugin for PreviewPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiStatePlugin::<GalleryUiState>::default(),
            PreviewInteractionPlugin,
            PreviewArgsPlugin,
        ))
        .add_observer(initialize)
        .add_systems(Update, (sync, publish).chain().after(UiIpcSet::Dispatch));
    }
}

impl From<(&Preview, &str)> for GalleryUiState {
    fn from((preview, url): (&Preview, &str)) -> Self {
        let current = StoryDefinition::from(preview.story);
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
        let address = PageAddress {
            url: url.to_string(),
            current: AddressOption {
                label_key: "gallery-title".into(),
                icon: Some(BuiltinIcon::Layers),
                intent: Some(AddressIntent::Navigate {
                    url: GalleryPlugin::url().into(),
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
                        label_key: if preview.story == Story::Icon {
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
        GalleryUiState {
            address,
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

fn publish(
    previews: Populated<
        (Entity, &Preview, Option<&PageMetadata>),
        Or<(Changed<Preview>, Changed<PageMetadata>)>,
    >,
    mut commands: Commands,
) {
    for (entity, preview, metadata) in &previews {
        let url = metadata.map_or_else(
            || String::from(preview.story),
            |metadata| metadata.url.clone(),
        );
        let state = GalleryUiState::from((preview, url.as_str()));
        commands.trigger(UiStateWrite::<GalleryUiState>::from_event(entity, &state));
    }
}
