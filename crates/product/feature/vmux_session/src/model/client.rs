use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::session::SessionId;
use vmux_ecs::{EntityTarget, PageMetadata};

use super::{MutationSet, Session};

pub(crate) struct MetadataClientPlugin;

impl Plugin for MetadataClientPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, project_views.after(MutationSet));
    }
}

fn project_views(
    sessions: Query<(&SessionId, Ref<Name>), With<Session>>,
    views: Populated<(Entity, Ref<EntityTarget<Session>>, Option<&Children>)>,
    mut metadata: Query<&mut PageMetadata>,
) {
    for (view, target, children) in &views {
        let Ok((id, name)) = sessions.get(vmux_ecs::EntityTargetOps(*target).entity()) else {
            continue;
        };
        if !target.is_added() && !target.is_changed() && !name.is_changed() {
            continue;
        }
        let url = crate::Route::Session(id.clone()).url();
        for entity in
            std::iter::once(view).chain(children.into_iter().flat_map(|children| children.iter()))
        {
            let Ok(mut page) = metadata.get_mut(entity) else {
                continue;
            };
            if crate::Route::parse(&page.url) == Some(crate::Route::Setup) {
                continue;
            }
            page.title = name.as_str().to_string();
            page.url.clone_from(&url);
        }
    }
}
