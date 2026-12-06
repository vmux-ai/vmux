use super::args::PreviewArgsPlugin;
use super::interaction::PreviewInteractionPlugin;
use super::{GalleryPlugin, Preview};
use bevy::prelude::{
    Add, App, Changed, Commands, Entity, EntityEvent, IntoScheduleConfigs, On, Or, Plugin, Query,
    Update,
};
use vmux_api::address::{AddressCrumb, AddressIntent, AddressOption, PageAddress};
use vmux_ecs::{PageMetadata, UiStatePlugin, UiStateWrite};

use crate::{GalleryUiState, Story};

pub(super) struct PreviewPlugin;

impl Plugin for PreviewPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiStatePlugin::<GalleryUiState>::default(),
            PreviewInteractionPlugin,
            PreviewArgsPlugin,
        ))
        .add_observer(initialize)
        .add_systems(
            Update,
            (sync, publish)
                .chain()
                .after(bevy_cef::prelude::UiEventSystems::Flush),
        );
    }
}

impl Preview {
    pub(super) fn address(&self, url: &str) -> PageAddress {
        let mut options = Vec::new();
        for story in Story::ALL {
            if story.category() != self.story.category() {
                continue;
            }
            options.push(AddressOption {
                label: story.name().into(),
                intent: Some(AddressIntent::Navigate { url: story.url() }),
                ..Default::default()
            });
        }
        PageAddress {
            url: url.to_string(),
            current: AddressOption {
                label_key: "gallery-title".into(),
                icon: Some(vmux_api::BuiltinIcon::Layers),
                intent: Some(AddressIntent::Navigate {
                    url: GalleryPlugin::url().into(),
                }),
                ..Default::default()
            },
            fixed: vec![
                AddressCrumb {
                    entry: AddressOption {
                        label_key: self.story.category().into(),
                        ..Default::default()
                    },
                    options,
                    ..Default::default()
                },
                AddressCrumb {
                    entry: AddressOption {
                        label: self.story.name().into(),
                        label_key: if self.story == Story::Icon {
                            "gallery-all-icons".into()
                        } else {
                            String::new()
                        },
                        intent: Some(AddressIntent::Navigate {
                            url: self.story.url(),
                        }),
                        ..Default::default()
                    },
                    active: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }
}

fn initialize(event: On<Add<Preview>>, mut previews: Query<(&PageMetadata, &mut Preview)>) {
    let Ok((metadata, mut preview)) = previews.get_mut(event.event_target()) else {
        return;
    };
    let story = Story::from_url(&metadata.url).unwrap_or(Story::Button);
    preview.reset(story);
}

fn sync(mut previews: Query<(&PageMetadata, &mut Preview), Changed<PageMetadata>>) {
    for (metadata, mut preview) in &mut previews {
        let story = Story::from_url(&metadata.url).unwrap_or(Story::Button);
        if preview.story != story {
            preview.reset(story);
        }
    }
}

type ChangedViews<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Preview, Option<&'static PageMetadata>),
    Or<(Changed<Preview>, Changed<PageMetadata>)>,
>;

fn publish(previews: ChangedViews, mut commands: Commands) {
    for (entity, preview, metadata) in &previews {
        let url = metadata.map_or_else(|| preview.story.url(), |metadata| metadata.url.clone());
        commands.trigger(UiStateWrite::<GalleryUiState>::from_event(
            entity,
            &preview.project(&url),
        ));
    }
}
