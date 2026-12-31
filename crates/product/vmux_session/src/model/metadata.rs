use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::session::SessionId;

use super::{DescriptionUpdateRequest, RenameRequest, Session};
use crate::AgentConversationTitle;

pub(crate) struct MetadataPlugin;

impl Plugin for MetadataPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<RenameRequest>()
            .add_message::<DescriptionUpdateRequest>()
            .add_observer(sync_conversation_title)
            .add_systems(
                Update,
                (rename, update_description)
                    .chain()
                    .in_set(crate::mutation::ReceiveSet),
            );
    }
}

fn sync_conversation_title(
    trigger: On<Insert<AgentConversationTitle>>,
    sessions: Query<(&SessionId, &AgentConversationTitle, &Name), With<Session>>,
    mut mutations: MessageWriter<crate::mutation::Request>,
) {
    let Ok((id, title, name)) = sessions.get(trigger.entity) else {
        return;
    };
    let title = title.0.trim();
    if !title.is_empty() && name.as_str() != title {
        mutations.write(crate::mutation::Request::from((
            id.clone(),
            crate::mutation::Mutation {
                name: Some(title.to_string()),
                ..crate::mutation::Mutation::from(crate::mutation::MutationKind::Rename)
            },
        )));
    }
}

fn rename(
    mut requests: PopulatedMessageReader<RenameRequest>,
    mut mutations: MessageWriter<crate::mutation::Request>,
) {
    for request in requests.read() {
        mutations.write(crate::mutation::Request::from((
            request.id.clone(),
            crate::mutation::Mutation {
                name: Some(request.name.clone()),
                ..crate::mutation::Mutation::from(crate::mutation::MutationKind::Rename)
            },
        )));
    }
}

fn update_description(
    mut requests: PopulatedMessageReader<DescriptionUpdateRequest>,
    mut mutations: MessageWriter<crate::mutation::Request>,
) {
    for request in requests.read() {
        mutations.write(crate::mutation::Request::from((
            request.id.clone(),
            crate::mutation::Mutation {
                description: Some(request.description.clone()),
                ..crate::mutation::Mutation::from(crate::mutation::MutationKind::Describe)
            },
        )));
    }
}
