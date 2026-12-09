use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{PageOpenTarget, UiStateWriter};

use super::OnboardingPhase;
use super::draft::{Catalog, Draft, DraftTitle};
use crate::onboarding::OnboardingUiState;

pub(super) struct ViewsPlugin;

impl Plugin for ViewsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (select_route, sync)
                .chain()
                .after(vmux_ecs::PageOpenSet::HandleKnownPages),
        )
        .add_systems(
            PostUpdate,
            (publish_readiness, publish)
                .chain()
                .in_set(OnboardingPhase::Publish),
        );
    }
}

#[derive(Component)]
#[require(crate::onboarding::KeyPending)]
pub struct SetupView;

#[derive(Component)]
pub struct SetupTarget;

#[derive(Component)]
struct RouteSelection(String);

fn select_route(
    views: Query<
        (Entity, &vmux_ecs::PageMetadata, Option<&RouteSelection>),
        (
            With<vmux_ecs::page::HostsPage>,
            Without<vmux_ecs::page::PrewarmedPage>,
        ),
    >,
    mut state: Query<(&mut Draft, &Catalog)>,
    mut commands: Commands,
) {
    let Ok((mut draft, catalog)) = state.single_mut() else {
        return;
    };
    for (view, metadata, applied) in &views {
        let Some(requested) = vmux_api::session::AgentSetupRoute::parse(&metadata.url) else {
            if applied.is_some() {
                commands.entity(view).remove::<RouteSelection>();
            }
            continue;
        };
        if applied.is_some_and(|applied| applied.0 == metadata.url) {
            continue;
        }
        if !catalog.0.iter().any(|agent| agent.id == requested.0) {
            continue;
        }
        if !draft.setup_started && !draft.starting {
            draft.agent_id = requested.0;
            draft.dirty = true;
        }
        commands
            .entity(view)
            .insert(RouteSelection(metadata.url.clone()));
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct PageOutput<'w, 's> {
    commands: Commands<'w, 's>,
    views: Query<'w, 's, Has<SetupView>, With<vmux_ecs::page::HostsPage>>,
}

impl PageOutput<'_, '_> {
    fn publish(&mut self, view: Entity, url: &str, label_key: &str, intent_url: String) {
        self.commands.trigger(vmux_ecs::UiEvent {
            page: view,
            payload: vmux_api::address::PageAddressPublish {
                address: vmux_api::address::PageAddress {
                    url: url.to_string(),
                    current: vmux_api::address::AddressOption {
                        label_key: label_key.to_string(),
                        icon: Some(vmux_api::BuiltinIcon::MessagesRound),
                        intent: Some(vmux_api::address::AddressIntent::Navigate {
                            url: intent_url,
                        }),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            },
        });
    }

    fn reset(&mut self, view: Entity) {
        if self.views.get(view).is_err() {
            return;
        }
        self.commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
                view,
                &crate::state::ChatUiStatePatch {
                    snapshot: Some(Box::new(crate::event::ChatSnapshot {
                        setup_pending: true,
                        status: "preparing".into(),
                        ..Default::default()
                    })),
                    transcript: Some(Box::new(crate::event::ChatTranscriptState::default())),
                    composer_draft: Some(crate::event::ChatComposerDraft::default()),
                    ..Default::default()
                },
            ),
        );
    }
}

fn sync(
    mut views: Query<
        (
            Entity,
            &mut vmux_ecs::PageMetadata,
            &ChildOf,
            Has<SetupView>,
            Has<crate::host::SessionView>,
            Has<vmux_ecs::page::PrewarmedPage>,
        ),
        With<vmux_ecs::page::HostsPage>,
    >,
    drafts: Query<(&Draft, &Catalog)>,
    sessions: Query<
        (
            Entity,
            &crate::SessionId,
            Option<&crate::AgentId>,
            Has<crate::SetupPending>,
            Option<&crate::RunState>,
            Has<vmux_ecs::ProcessAnchor>,
        ),
        With<crate::Session>,
    >,
    targets: Query<(&vmux_ecs::EntityTarget<crate::Session>, Has<SetupTarget>)>,
    mut output: PageOutput,
) {
    let projected = drafts.single().ok();
    let draft = projected.map(|(draft, _)| draft);
    let desired = draft.and_then(|draft| {
        if !draft.setup_started || draft.session_id.is_empty() {
            return None;
        }
        sessions.iter().find(|(_, id, agent, ..)| {
            id.0 == draft.session_id && agent.is_some_and(|agent| agent.0 == draft.agent_id)
        })
    });
    for (view, mut metadata, parent, setup, session_view, prewarmed) in &mut views {
        if crate::Route::parse(&metadata.url) != Some(crate::Route::Setup) {
            if setup {
                output.commands.entity(view).remove::<SetupView>();
            }
            continue;
        }
        if !setup {
            output.commands.entity(view).insert(SetupView);
        }
        if prewarmed {
            continue;
        }
        let stack = parent.parent();
        let desired = desired.filter(|(session, ..)| {
            draft.is_some_and(|draft| !draft.paused)
                || (session_view
                    && targets.get(stack).is_ok_and(|(target, setup)| {
                        setup && vmux_ecs::EntityTargetOps(*target).entity() == *session
                    }))
        });
        if let Some((session, id, _, pending, state, attached)) = desired {
            let bound = targets.get(stack).is_ok_and(|(target, setup)| {
                setup && vmux_ecs::EntityTargetOps(*target).entity() == session
            });
            if bound
                && session_view
                && !pending
                && attached
                && matches!(
                    state,
                    Some(
                        crate::RunState::Idle
                            | crate::RunState::Streaming
                            | crate::RunState::AwaitingApproval
                    )
                )
            {
                metadata.url = crate::Route::Session(id.clone()).url();
                output.commands.entity(view).remove::<SetupView>();
                output.commands.entity(stack).remove::<SetupTarget>();
                output.publish(view, &metadata.url, "sessions-title", metadata.url.clone());
                continue;
            }
            if !bound {
                output
                    .commands
                    .entity(view)
                    .remove::<(crate::host::SessionView, crate::host::ChatSynced)>();
                output.reset(view);
                output.commands.entity(stack).insert((
                    vmux_ecs::EntityTarget::<crate::Session>::new(session),
                    SetupTarget,
                ));
                output.commands.write_message(vmux_ecs::PageOpenRequest {
                    target: PageOpenTarget::Stack(stack),
                    url: crate::Route::Setup.url(),
                    request_id: None,
                });
            }
        } else {
            output
                .commands
                .entity(stack)
                .remove::<(vmux_ecs::EntityTarget<crate::Session>, SetupTarget)>();
            if session_view {
                output
                    .commands
                    .entity(view)
                    .remove::<crate::host::SessionView>();
            }
        }
        let title = projected
            .map(|(draft, catalog)| DraftTitle(draft, catalog).text())
            .unwrap_or_else(|| vmux_ui::i18n::translate("onboarding-setup"));
        if metadata.title != title {
            metadata.title = title;
        }
        if setup && !metadata.is_changed() {
            continue;
        }
        output.publish(
            view,
            &metadata.url,
            "onboarding-setup",
            crate::Route::Setup.url(),
        );
    }
}

fn publish_readiness(
    drafts: Query<&Draft>,
    sessions: Query<(&crate::SessionId, Has<crate::SetupPending>), With<crate::Session>>,
    pages: Query<(Entity, &vmux_ecs::PageMetadata), With<vmux_ecs::page::HostsPage>>,
    mut writer: UiStateWriter<vmux_api::session::SetupReadinessUiState>,
) {
    let Ok(draft) = drafts.single() else {
        return;
    };
    let pending = draft.paused
        || draft.starting
        || draft.failed
        || draft.setup_started
            && (draft.session_id.is_empty()
                || sessions
                    .iter()
                    .any(|(id, pending)| id.0 == draft.session_id && pending));
    let next = vmux_api::session::SetupReadinessUiState { pending };
    for (view, metadata) in &pages {
        let is_start = vmux_api::VmuxRoute::parse(&metadata.url)
            .is_some_and(|route| route.is_host("start") && route.is_root());
        if is_start {
            writer.push_if_changed(view, next.clone());
        }
    }
}

fn publish(
    state: Query<(&Draft, &Catalog)>,
    views: Query<
        (Entity, &ChildOf, Has<crate::host::SessionView>),
        Or<(With<SetupView>, With<crate::host::SessionView>)>,
    >,
    targets: Query<(&vmux_ecs::EntityTarget<crate::Session>, Has<SetupTarget>)>,
    sessions: Query<&crate::SessionId, With<crate::Session>>,
    mut writer: UiStateWriter<OnboardingUiState>,
) {
    let Ok((draft, catalog)) = state.single() else {
        return;
    };
    let mut next = OnboardingUiState {
        agents: catalog.0.clone(),
        agent_id: draft.agent_id.clone(),
        starting: draft.starting,
        session_id: draft.session_id.clone(),
        failed: draft.failed,
        paused: draft.paused,
        replies: draft.replies.clone(),
        key_entry_requested: draft.key_entry_requested,
    };
    for (view, parent, session_view) in &views {
        next.starting = draft.starting
            || (!session_view && targets.get(parent.parent()).is_ok_and(|(_, setup)| setup));
        next.session_id = if session_view {
            targets
                .get(parent.parent())
                .ok()
                .and_then(|(target, _)| {
                    let id = sessions
                        .get(vmux_ecs::EntityTargetOps(*target).entity())
                        .ok()?;
                    (id.0 == draft.session_id).then(|| id.0.clone())
                })
                .unwrap_or_default()
        } else {
            String::new()
        };
        next.key_entry_requested =
            draft.key_entry_requested && (!session_view || !next.session_id.is_empty());
        next.replies = if session_view && next.session_id.is_empty() {
            Vec::new()
        } else {
            draft.replies.clone()
        };
        writer.push_if_changed(view, next.clone());
    }
}
