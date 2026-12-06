use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::session::SessionId;

use super::{DescriptionUpdateRequest, RenameRequest, Session};
use crate::AgentConversationTitle;

pub(crate) struct MetadataPlugin;

impl Plugin for MetadataPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<crate::mutation::MutationPlugin>() {
            app.add_plugins(crate::mutation::MutationPlugin);
        }
        app.add_message::<RenameRequest>()
            .add_message::<DescriptionUpdateRequest>()
            .add_systems(
                Update,
                (sync_conversation_title, rename, update_description)
                    .chain()
                    .in_set(crate::mutation::ReceiveSet),
            );
    }
}

fn sync_conversation_title(
    sessions: Query<
        (&SessionId, &AgentConversationTitle, &Name),
        (With<Session>, Changed<AgentConversationTitle>),
    >,
    mut mutations: MessageWriter<crate::mutation::Request>,
) {
    for (id, title, name) in &sessions {
        let title = title.0.trim();
        if !title.is_empty() && name.as_str() != title {
            mutations.write(crate::mutation::Request::local(
                id.clone(),
                crate::mutation::Mutation::rename(title.to_string()),
            ));
        }
    }
}

fn rename(
    mut requests: MessageReader<RenameRequest>,
    mut mutations: MessageWriter<crate::mutation::Request>,
) {
    for request in requests.read() {
        mutations.write(crate::mutation::Request::local(
            request.id.clone(),
            crate::mutation::Mutation::rename(request.name.clone()),
        ));
    }
}

fn update_description(
    mut requests: MessageReader<DescriptionUpdateRequest>,
    mut mutations: MessageWriter<crate::mutation::Request>,
) {
    for request in requests.read() {
        mutations.write(crate::mutation::Request::local(
            request.id.clone(),
            crate::mutation::Mutation::describe(request.description.clone()),
        ));
    }
}
