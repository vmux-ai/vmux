use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::media::MediaKind;
use vmux_api::protocol::{AgentAttachment, SharedFailure, SharedResponse};
use vmux_contract::session::SessionId;
use vmux_ecs::{EntityTarget, OperationTarget, Uuid};

use super::files::{FileFacts, Home};
use super::{CollectPhase, InputIo, Prompt, PromptFileIo, PromptPhase, SubmitPhase};
use crate::acp::AcpSendPrompt;
use crate::remote::{Live, Response, Waiting};
use crate::service::runtime::AcpService;
use crate::service::task::{
    Accepted, Joined, JoinedResult, Loan, Output, RemoteBlockingTask, RemoteNativeTask,
};

pub(super) struct PromptPlugin;

impl Plugin for PromptPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, collect_file.in_set(CollectPhase::Prompt))
            .add_systems(Update, validate.in_set(SubmitPhase::Validate))
            .add_systems(Update, submit_file.in_set(SubmitPhase::PromptFile))
            .add_systems(Update, submit_input.in_set(SubmitPhase::PromptInput));
    }
}

fn validate(
    mut prompts: Populated<(Entity, &mut Prompt), Without<Response>>,
    mut commands: Commands,
) {
    for (entity, mut prompt) in &mut prompts {
        if !matches!(prompt.phase, PromptPhase::Validate) {
            continue;
        }
        if prompt.text.trim().is_empty()
            || prompt.text.len() > Prompt::MAX_PROMPT_BYTES
            || prompt.paths.len() > Prompt::MAX_ATTACHMENTS
        {
            commands
                .entity(entity)
                .insert(Response(SharedResponse::Failed(SharedFailure::Invalid)));
        } else {
            prompt.phase = PromptPhase::Home;
        }
    }
}

fn submit_file(
    mut prompts: Populated<
        (
            Entity,
            &mut Prompt,
            &EntityTarget<AcpService>,
            &Uuid,
            &Loan,
            &Home,
        ),
        (Without<Waiting>, Without<Response>),
    >,
    mut commands: Commands,
) {
    for (entity, mut prompt, owner, uuid, loan, _) in &mut prompts {
        if !matches!(prompt.phase, PromptPhase::Files) {
            continue;
        }
        if prompt.attachments.len() == prompt.paths.len() {
            prompt.phase = PromptPhase::Input;
            continue;
        }
        let path = prompt.paths[prompt.attachments.len()].clone();
        let native = commands
            .spawn((
                RemoteBlockingTask::from((
                    loan,
                    Accepted {
                        owner: Entity::from(*owner),
                        uuid: uuid.clone(),
                    },
                    move || FileFacts::from(path),
                )),
                OperationTarget::new(entity),
            ))
            .id();
        commands.entity(native).insert(PromptFileIo);
        commands.entity(entity).insert(Waiting(native));
    }
}

fn collect_file(
    mut tasks: Populated<
        (
            Entity,
            &mut Output<FileFacts>,
            &Joined,
            &Accepted,
            Option<&OperationTarget>,
        ),
        With<PromptFileIo>,
    >,
    mut prompts: Query<(&mut Prompt, &Home)>,
    mut live: Live,
) {
    for (entity, mut output, joined, accepted, target) in &mut tasks {
        if let Some(target) = live.accepts(entity, accepted, target) {
            live.commands.entity(target).remove::<Waiting>();
            let result = JoinedResult::from((&mut *output, joined)).0;
            let mut valid = false;
            if let Ok(facts) = result
                && let (Some(path), Some(metadata)) = (facts.canonical, facts.metadata)
                && let Ok((mut prompt, home)) = prompts.get_mut(target)
                && path.starts_with(&home.canonical)
                && metadata.is_file()
                && metadata.len() <= Prompt::MAX_ATTACHMENT_BYTES
                && let Some(total) = prompt.total.checked_add(metadata.len())
                && total <= Prompt::MAX_ATTACHMENT_TOTAL_BYTES
                && let Some(name) = path.file_name()
            {
                prompt.total = total;
                prompt.attachments.push(AgentAttachment {
                    name: name.to_string_lossy().into_owned(),
                    mime_type: MediaKind::attachment_mime(&path.to_string_lossy()).to_string(),
                    path: path.to_string_lossy().into_owned(),
                    size: metadata.len(),
                });
                valid = true;
            }
            if !valid {
                live.commands
                    .entity(target)
                    .insert(Response(SharedResponse::Failed(SharedFailure::Invalid)));
            }
        } else {
            live.fail_stale(entity, accepted, target);
        }
        live.commands.entity(entity).despawn();
    }
}

fn submit_input(
    prompts: Populated<
        (
            Entity,
            &Prompt,
            &SessionId,
            &EntityTarget<AcpService>,
            &Uuid,
            &Loan,
        ),
        (Without<Waiting>, Without<Response>),
    >,
    services: Query<&AcpService>,
    mut commands: Commands,
) {
    for (entity, prompt, sid, owner, uuid, loan) in &prompts {
        if !matches!(prompt.phase, PromptPhase::Input) {
            continue;
        }
        let Ok(service) = services.get(Entity::from(*owner)) else {
            continue;
        };
        let sessions = service.sessions.clone();
        let sid = sid.0.clone();
        let text = prompt.text.clone();
        let context = prompt.context.clone();
        let attachments = prompt.attachments.clone();
        let preferred_mode = prompt.preferred_mode.clone();
        let native = commands
            .spawn((
                RemoteNativeTask::from((
                    loan,
                    Accepted {
                        owner: Entity::from(*owner),
                        uuid: uuid.clone(),
                    },
                    async move {
                        AcpSendPrompt {
                            sessions,
                            sid,
                            text,
                            context,
                            attachments,
                            preferred_mode,
                        }
                        .await
                    },
                )),
                OperationTarget::new(entity),
            ))
            .id();
        commands.entity(native).insert(InputIo);
        commands.entity(entity).insert(Waiting(native));
    }
}
