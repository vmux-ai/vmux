use std::iter;
#[cfg(host)]
use std::marker::PhantomData;
#[cfg(host)]
use vmux_api::session::SessionRouteUrl;

use bevy_app::{App, Plugin};
#[cfg(host)]
use bevy_app::{PreStartup, Startup, Update};
#[cfg(host)]
use bevy_ecs::prelude::*;
#[cfg(host)]
use bevy_reflect::Reflect;
#[cfg(host)]
use vmux_contract::store::WorkspaceRestoreValidator;
#[cfg(host)]
use vmux_ecs::host_spawn::{HostSpawnRoute, HostSpawnRouteKind};
#[cfg(host)]
use vmux_ecs::page::{PageManifestPlugin, PrewarmPage};
#[cfg(host)]
use vmux_ecs::{EntityTarget, PageMetadata};
#[cfg(host)]
use vmux_manifest::manifest::ManifestPlugin;
#[cfg(host)]
use vmux_store::StoreValidatorPlugin;
#[cfg(host)]
use vmux_ui::i18n::translate;

#[cfg(host)]
use crate::model::{MutationSet, Session};
#[cfg(host)]
use crate::platform::SUPPORTS_LOCAL_HOST;

#[cfg(host)]
pub use catalog::{ScopeProjectionRequest, SessionCatalogView, SessionManagerView};
pub use conversation::{
    Agents, Conversation, LiveTurn, Log, LogSession, Reported, SessionConversationLogs, Submitted,
};
#[cfg(host)]
pub use handoff::{HandoffEvent, HandoffEventBatch, ImportedConversation, SessionHandoffMessages};
#[cfg(host)]
pub use media::AttachmentHydrationRequest;
pub use model::{ChatModeStateChanged, ChatModelStateChanged, Models};
#[cfg(host)]
pub use onboarding::{ProvidersChanged, SetupTarget, SetupView};
#[cfg(host)]
pub use prompt::RecoverPrompt;
pub use prompt::{Attach, Attachments, Browsed, RemoveAttachment};
#[cfg(host)]
pub use session::{
    ChatAttachmentProjection, ChatBranchesProjection, ChatComposerContext, ChatHistoryOutcome,
    ChatHistoryQuery, ChatMediaProjection, ChatResumeProjection, ChatSnapshotProjection,
    ChatSynced, ChatTranscriptProjection, PendingAgentChoice, SessionView, SessionViews,
    StartRequest, TranscriptPage, TranscriptTail, USER_CHOICE_REQUESTED,
};
pub use state::{ChatRuntime, PublishComposerEffect, RepublishChatUiState};
#[cfg(host)]
pub use tool::ChatToolPlugin;

#[cfg(host)]
mod catalog;
#[cfg(host)]
mod command_bar;
#[cfg(host)]
mod compare;
#[cfg(host)]
mod composer;
#[cfg(host)]
mod connectors;
mod conversation;
mod group;
#[cfg(host)]
mod handoff;
#[cfg(host)]
mod key;
#[cfg(host)]
mod live_view;
#[cfg(host)]
mod manager;
#[cfg(all(test, host))]
pub(crate) mod manager_fixture;
#[cfg(host)]
mod manager_operations;
#[cfg(host)]
mod mcp_scope;
#[cfg(host)]
pub(crate) mod media;
mod model;
#[cfg(host)]
mod onboarding;
mod presentation;
mod projection;
mod prompt;
#[cfg(host)]
mod resume;
#[cfg(host)]
mod session;
mod state;
#[cfg(host)]
mod tool;
#[cfg(host)]
mod transcript;
#[cfg(host)]
mod workflow;

#[vmux_page::page]
pub struct SessionPlugin;

impl Plugin for SessionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            state::ChatUiStatePlugin,
            model::ChatModelPlugin,
            prompt::ChatPromptPlugin,
            conversation::ChatConversationPlugin,
        ));
        #[cfg(host)]
        if SUPPORTS_LOCAL_HOST {
            app.add_plugins((
                crate::SessionHostPlugin,
                StoreValidatorPlugin::<SessionUrlStoreCheck>::new("Session URL", |body| {
                    bool::from(crate::route::SessionManagerRoute(body))
                }),
            ))
            .add_systems(PreStartup, (spawn_store_validator, prewarm))
            .add_systems(Startup, register_route)
            .add_systems(Update, project_views.after(MutationSet));
            #[cfg(feature = "preferences")]
            app.add_plugins(crate::preferences::PreferencesPlugin);
        }
        #[cfg(host)]
        app.add_plugins((
            ManifestPlugin::new(crate::Feature::MANIFEST),
            PageManifestPlugin::new(Self::manifest()),
            catalog::CatalogPlugin,
            resume::ResumePlugin,
            session::ChatHostPlugin,
            connectors::SessionConnectorsPlugin,
            command_bar::CommandBarPlugin,
            transcript::TranscriptPlugin,
            onboarding::OnboardingPlugin,
        ));
    }
}

#[cfg(host)]
fn prewarm(mut commands: Commands) {
    commands.spawn(PrewarmPage::exact(
        vmux_api::VmuxRoute::SESSIONS_ROOT,
        translate("sessions-title"),
        1,
    ));
    commands.spawn(PrewarmPage::renderer(
        crate::route::SETUP_URL,
        translate("onboarding-setup"),
        1,
    ));
}

#[cfg(host)]
#[derive(Reflect)]
struct SessionUrlStoreCheck;

#[cfg(host)]
fn spawn_store_validator(mut commands: Commands) {
    commands.spawn(WorkspaceRestoreValidator::from((
        PhantomData::<crate::SessionId>,
        "Session ID",
    )));
}

#[cfg(host)]
fn register_route(mut commands: Commands) {
    commands.spawn(HostSpawnRoute {
        kind: HostSpawnRouteKind::Subtree,
        target: vmux_api::VmuxRoute::SESSIONS_ROOT,
    });
    commands.spawn(HostSpawnRoute {
        kind: HostSpawnRouteKind::Page,
        target: crate::route::SETUP_URL,
    });
}

#[cfg(host)]
fn project_views(
    sessions: Query<(&crate::SessionId, Ref<Name>), With<Session>>,
    views: Populated<(Entity, Ref<EntityTarget<Session>>, Option<&Children>)>,
    mut metadata: Query<&mut PageMetadata>,
) {
    for (view, target, children) in &views {
        let Ok((id, name)) = sessions.get(Entity::from(*target)) else {
            continue;
        };
        if !target.is_added() && !target.is_changed() && !name.is_changed() {
            continue;
        }
        let url = String::from(SessionRouteUrl(&crate::Route::Session(id.clone()), "vmux"));
        for entity in
            iter::once(view).chain(children.into_iter().flat_map(|children| children.iter()))
        {
            let Ok(mut page) = metadata.get_mut(entity) else {
                continue;
            };
            if crate::Route::try_from(page.url.as_str()).ok() == Some(crate::Route::Setup) {
                continue;
            }
            page.title = name.as_str().to_string();
            page.url.clone_from(&url);
        }
    }
}

#[cfg(all(test, host))]
mod tests {
    use super::*;
    use crate::model::{EntityPlugin, MetadataPlugin, StagePlugin};
    use crate::{AgentConversationTitle, RenameRequest, SetupPending};

    #[test]
    fn renamed_session_updates_view_metadata() {
        let mut app = App::new();
        app.add_plugins(crate::SessionDomainPlugin)
            .add_systems(Update, project_views.after(MutationSet));
        let session = app
            .world_mut()
            .spawn((
                Session,
                crate::SessionId("session-1".into()),
                Name::new("Before"),
            ))
            .id();
        let stack = app
            .world_mut()
            .spawn((
                EntityTarget::<Session>::new(session),
                PageMetadata {
                    url: String::new(),
                    title: String::new(),
                    icon: Default::default(),
                    bg_color: None,
                },
            ))
            .id();
        app.update();

        app.world_mut()
            .resource_mut::<Messages<RenameRequest>>()
            .write(RenameRequest {
                id: crate::SessionId("session-1".into()),
                name: "After".into(),
            });
        app.update();

        let metadata = app.world().get::<PageMetadata>(stack).unwrap();
        assert_eq!(metadata.title, "After");
        assert_eq!(metadata.url, "vmux://sessions/session-1");
        assert_eq!(
            app.world().get::<AgentConversationTitle>(session),
            Some(&AgentConversationTitle("After".into()))
        );
    }

    #[test]
    fn binding_and_renaming_a_setup_session_preserves_its_topic_and_guide_title() {
        let mut app = App::new();
        app.add_plugins((
            crate::mutation::MutationPlugin,
            EntityPlugin,
            MetadataPlugin,
            StagePlugin,
        ))
        .add_systems(Update, project_views.after(MutationSet));
        let session = app
            .world_mut()
            .spawn((
                Session,
                crate::SessionId("setup-session".into()),
                Name::new("New conversation"),
                SetupPending,
            ))
            .id();
        let stack = app
            .world_mut()
            .spawn((
                EntityTarget::<Session>::new(session),
                PageMetadata {
                    url: String::from(SessionRouteUrl(&crate::Route::Setup, "vmux")),
                    title: "Setup Agent".into(),
                    ..Default::default()
                },
            ))
            .id();
        let view = app
            .world_mut()
            .spawn((
                ChildOf(stack),
                PageMetadata {
                    url: String::from(SessionRouteUrl(&crate::Route::Setup, "vmux")),
                    title: "Setup Agent".into(),
                    ..Default::default()
                },
            ))
            .id();
        app.update();
        app.world_mut().write_message(RenameRequest {
            id: crate::SessionId("setup-session".into()),
            name: "Connected agent".into(),
        });
        app.update();
        for entity in [stack, view] {
            let page = app.world().get::<PageMetadata>(entity).unwrap();
            assert_eq!(page.url, "vmux://start/onboarding/agent");
            assert_eq!(page.title, "Setup Agent");
        }
        assert_eq!(
            app.world().get::<Name>(session).unwrap().as_str(),
            "Connected agent"
        );
    }
}
