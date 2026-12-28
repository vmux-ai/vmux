use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_api::team::{
    TeamAccountCancelRequest, TeamAccountConnectRequest, TeamAccountDisconnectRequest,
    TeamAccountState, TeamProfileImportRequest, TeamProfileKeepLocalRequest,
    TeamProfileSyncRequest, TeamProfileUseRemoteRequest,
};
use vmux_ecs::{DomainSet, PipelinePlugin, UiIpcEventPlugin};

mod commands;
mod projection;

pub(crate) struct AccountLinkPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct AccountProjectionSet;

impl bevy_app::Plugin for AccountLinkPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            PipelinePlugin,
            UiIpcEventPlugin::<(
                TeamAccountConnectRequest,
                TeamAccountDisconnectRequest,
                TeamAccountCancelRequest,
                TeamProfileSyncRequest,
                TeamProfileImportRequest,
                TeamProfileKeepLocalRequest,
                TeamProfileUseRemoteRequest,
            )>::default(),
            commands::CommandsPlugin,
            projection::ProjectionPlugin,
        ))
        .configure_sets(Update, AccountProjectionSet.after(DomainSet::Reconcile));
    }
}

#[derive(Component, Clone, Debug, PartialEq)]
pub(crate) struct ProjectedAccountState(pub(crate) TeamAccountState);

#[derive(Component)]
#[relationship(relationship_target = PendingProfileSyncs)]
struct PendingSync {
    operation_id: Uuid,
    #[relationship]
    profile: Entity,
}

#[derive(Component)]
#[relationship_target(relationship = PendingSync)]
struct PendingProfileSyncs(Vec<Entity>);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::Team;
    use vmux_contract::ProfileId;
    use vmux_contract::account::{
        Account, CancelConnectRequest, ConnectRequest, DisconnectRequest, MutationCompleted, Owner,
        Profile, Root, SyncRequest,
    };
    #[cfg(feature = "profile-sync")]
    use vmux_contract::account::{ImportRequest, KeepLocalRequest, UseRemoteRequest};
    use vmux_ecs::{Active, Ready, Revision, UiEvent, Uuid as Id};

    #[test]
    fn pending_sync_links_to_profile_and_clears_on_profile_despawn() {
        let mut app = App::new();
        app.add_message::<ConnectRequest>()
            .add_message::<DisconnectRequest>()
            .add_message::<CancelConnectRequest>()
            .add_message::<SyncRequest>()
            .add_message::<MutationCompleted>()
            .add_plugins(AccountLinkPlugin);
        #[cfg(feature = "profile-sync")]
        app.add_message::<ImportRequest>()
            .add_message::<KeepLocalRequest>()
            .add_message::<UseRemoteRequest>();
        let root = app.world_mut().spawn((Root, Active, Ready)).id();
        let account_uuid = Uuid::new_v4();
        let account = app
            .world_mut()
            .spawn((
                Account,
                Id(account_uuid.to_string()),
                Revision(1),
                ChildOf(root),
            ))
            .id();
        let profile_uuid = Uuid::new_v4();
        let profile = app
            .world_mut()
            .spawn((
                Profile,
                Id(profile_uuid.to_string()),
                ProfileId("default".into()),
                Owner(account),
            ))
            .id();
        let view = app.world_mut().spawn(Team).id();
        app.update();

        app.world_mut().trigger(UiEvent {
            page: view,
            payload: TeamProfileSyncRequest {
                account_id: account_uuid.to_string(),
                binding_revision: 1,
                profile_id: profile_uuid.to_string(),
                enabled: true,
            },
        });
        app.update();

        let pending = app.world().get::<PendingSync>(root).unwrap();
        assert_eq!(pending.profile, profile);
        assert_eq!(
            app.world().get::<PendingProfileSyncs>(profile).unwrap().0,
            vec![root]
        );

        app.world_mut().despawn(profile);
        assert!(app.world().get::<PendingSync>(root).is_none());
    }
}
