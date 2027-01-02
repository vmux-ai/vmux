use std::path::PathBuf;
use std::sync::Arc;
#[cfg(test)]
use vmux_api::protocol::AgentPromptComposition;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_api::protocol::AgentPromptEnvelope;
use vmux_api::session::Message;
use vmux_contract::session::surface::{
    HandoffEvent, HandoffEventBatch, ImportedConversation, SessionHandoffMessages,
};
use vmux_contract::session::{AgentId, MessageContent, SessionId};
use vmux_ecs::{CascadeRemovePlugin, Operation, OperationBundle, OperationState};
use vmux_job::{
    CancelToken, JobSet, JobWake, Lane, WorkerRuntime, WorkerTaskFailed, WorkerTaskPlugin,
    WorkerTaskRunning, WorkerTaskSpawned,
};
use vmux_path::{AtomicPublication, BoundedRegular, DirectoryTreeCreated};

use crate::AcpSessionId;
use crate::host::event::AcpSessionCreated;

pub(super) struct HandoffPlugin;

impl Plugin for HandoffPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            WorkerTaskPlugin::<LoadHandoffOutcome>::default(),
            WorkerTaskPlugin::<SaveHandoffOutcome>::default(),
            CascadeRemovePlugin::<AcpSessionId, HandoffSaved>::default(),
        ))
        .add_systems(Startup, spawn)
        .add_systems(
            Update,
            (
                request_load.before(JobSet::Submit),
                request_save
                    .after(vmux_transport::ServiceMessageSet)
                    .before(JobSet::Submit),
                (submit_load, submit_save).in_set(JobSet::Submit),
                apply_load.after(JobSet::Apply),
                apply_save.after(JobSet::Apply),
            ),
        );
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct PendingHandoff {
    pub context: String,
    pub sent: bool,
}

#[derive(Component)]
struct HandoffRoot(PathBuf);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct HandoffRecord {
    source_agent: String,
    source_sid: String,
    messages: Vec<Message>,
    truncated: bool,
    first_prompt: Option<String>,
}

impl HandoffRecord {
    const LIMIT: usize = 16 * 1024 * 1024;
}

impl From<(&HandoffRoot, &str, &str)> for PendingLoadHandoff {
    fn from((root, agent_id, session_id): (&HandoffRoot, &str, &str)) -> Self {
        let hex_component = |value: &str| {
            let mut encoded = String::with_capacity(value.len() * 2);
            for byte in value.as_bytes() {
                encoded.push_str(&format!("{byte:02x}"));
            }
            encoded
        };
        Self(
            root.0
                .join(hex_component(agent_id))
                .join(format!("{}.json", hex_component(session_id))),
        )
    }
}

impl TryFrom<&[u8]> for HandoffRecord {
    type Error = serde_json::Error;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        let mut record = serde_json::from_slice::<Self>(bytes)?;
        let mut fallback = record.first_prompt.as_deref();
        for message in &mut record.messages {
            let Message::User { text, .. } = message else {
                continue;
            };
            let prompt = AgentPromptEnvelope(text);
            if let Some(display_text) = Option::<&str>::from(prompt).map(str::to_string) {
                *text = display_text;
            } else if bool::from(prompt)
                && let Some(display_text) = fallback.take()
            {
                *text = display_text.to_string();
            }
        }
        Ok(record)
    }
}

impl TryFrom<&HandoffRecord> for Vec<u8> {
    type Error = String;

    fn try_from(record: &HandoffRecord) -> Result<Self, Self::Error> {
        let bytes = serde_json::to_vec(record)
            .map_err(|error| format!("serialize handoff record: {error}"))?;
        if bytes.len() > HandoffRecord::LIMIT {
            return Err("handoff record exceeds the 16 MiB limit".into());
        }
        Ok(bytes)
    }
}

#[derive(Component, Clone)]
struct PendingLoadHandoff(PathBuf);

#[derive(Component)]
struct LoadHandoffOutcome(Option<HandoffRecord>);

#[derive(Component, Clone)]
struct PendingSaveHandoff {
    path: PathBuf,
    bytes: Arc<[u8]>,
}

#[derive(Component)]
struct SaveHandoffOutcome(Result<(), String>);

fn submit_load(
    pending: Populated<
        (Entity, &PendingLoadHandoff, &OperationState),
        (
            With<Operation>,
            Without<WorkerTaskRunning<LoadHandoffOutcome>>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = request.0.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let record = if bool::from(&cancel) {
                    None
                } else {
                    Vec::<u8>::try_from(BoundedRegular(path.as_ref(), HandoffRecord::LIMIT as u64))
                        .ok()
                        .and_then(|bytes| HandoffRecord::try_from(bytes.as_slice()).ok())
                };
                LoadHandoffOutcome(record)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingLoadHandoff>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_save(
    pending: Populated<
        (Entity, &PendingSaveHandoff, &OperationState),
        (
            With<Operation>,
            Without<WorkerTaskRunning<SaveHandoffOutcome>>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = request.path.clone();
        let bytes = request.bytes.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let outcome = if bool::from(&cancel) {
                    Err("handoff write canceled".into())
                } else {
                    (|| -> Result<(), String> {
                        let parent = path
                            .parent()
                            .ok_or_else(|| format!("invalid handoff path {}", path.display()))?;
                        DirectoryTreeCreated::try_from(parent).map_err(|error| {
                            format!("create handoff directory {}: {error}", parent.display())
                        })?;
                        AtomicPublication::from((path.as_ref(), bytes.as_ref()))
                            .result
                            .map_err(|error| {
                                format!("write handoff record {}: {error}", path.display())
                            })
                    })()
                };
                SaveHandoffOutcome(outcome)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingSaveHandoff>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(Component)]
#[relationship(relationship_target = HandoffLoads)]
struct LoadHandoff {
    #[relationship]
    session: Entity,
    agent_id: String,
    acp_session_id: AcpSessionId,
}

#[derive(Component)]
#[relationship_target(relationship = LoadHandoff, linked_spawn)]
struct HandoffLoads(Vec<Entity>);

#[derive(Component)]
struct SaveHandoff;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct HandoffSaved;

fn spawn(existing: Query<(), With<HandoffRoot>>, mut commands: Commands) {
    if !existing.is_empty() {
        return;
    }
    commands.spawn((
        Name::new("Agent handoff directory"),
        HandoffRoot(
            PathBuf::from(vmux_profile::StateDirectory(&vmux_profile::Paths::from(())))
                .join("handoffs"),
        ),
    ));
}

fn request_load(
    root: Single<&HandoffRoot>,
    sessions: Populated<
        (Entity, &AgentId, &AcpSessionId),
        (Added<AcpSessionId>, Without<ImportedConversation>),
    >,
    mut commands: Commands,
) {
    for (session, agent_id, session_id) in &sessions {
        let load = PendingLoadHandoff::from((*root, agent_id.0.as_str(), session_id.0.as_str()));
        commands.spawn((
            OperationBundle::named("acp.handoff.load"),
            LoadHandoff {
                session,
                agent_id: agent_id.0.clone(),
                acp_session_id: session_id.clone(),
            },
            load,
        ));
    }
}

fn apply_load(
    completed: Populated<
        (
            Entity,
            &LoadHandoff,
            Option<&LoadHandoffOutcome>,
            Option<&WorkerTaskFailed<LoadHandoffOutcome>>,
        ),
        Or<(
            With<LoadHandoffOutcome>,
            With<WorkerTaskFailed<LoadHandoffOutcome>>,
        )>,
    >,
    sessions: Query<(&AgentId, &AcpSessionId), Without<ImportedConversation>>,
    mut commands: Commands,
) {
    for (operation, load, outcome, _) in &completed {
        if let Some(LoadHandoffOutcome(Some(record))) = outcome
            && let Ok((agent_id, session_id)) = sessions.get(load.session)
            && agent_id.0 == load.agent_id
            && *session_id == load.acp_session_id
        {
            commands.entity(load.session).insert(ImportedConversation {
                source_agent: record.source_agent.clone(),
                source_sid: record.source_sid.clone(),
                truncated: record.truncated,
                first_prompt: record.first_prompt.clone(),
            });
            for event in HandoffEventBatch::from((load.session, record.messages.clone())).0 {
                commands.spawn(event);
            }
        }
        commands.entity(operation).despawn();
    }
}

fn request_save(
    root: Single<&HandoffRoot>,
    mut created: MessageReader<AcpSessionCreated>,
    sessions: Query<
        (
            Entity,
            &SessionId,
            &AgentId,
            Option<&AcpSessionId>,
            &ImportedConversation,
        ),
        Without<HandoffSaved>,
    >,
    handoffs: Query<(&ChildOf, &vmux_ecs::Order, &MessageContent), With<HandoffEvent>>,
    mut commands: Commands,
) {
    let created_events: Vec<(String, String)> = created
        .read()
        .map(|event| (event.sid.clone(), event.acp_session_id.clone()))
        .collect();
    for (session, session_id, agent_id, acp_session_id, imported) in &sessions {
        if imported.first_prompt.is_none() {
            continue;
        }
        let Some(remote_id) = acp_session_id
            .map(|id| id.0.as_str())
            .filter(|id| !id.is_empty())
            .or_else(|| {
                created_events
                    .iter()
                    .find(|(sid, _)| sid == &session_id.0)
                    .map(|(_, id)| id.as_str())
                    .filter(|id| !id.is_empty())
            })
        else {
            continue;
        };
        let record = HandoffRecord {
            source_agent: imported.source_agent.clone(),
            source_sid: imported.source_sid.clone(),
            messages: SessionHandoffMessages::from((session, handoffs.iter())).0,
            truncated: imported.truncated,
            first_prompt: imported.first_prompt.clone(),
        };
        let bytes = match Vec::try_from(&record) {
            Ok(bytes) => bytes,
            Err(error) => {
                tracing::warn!("acp: failed to encode handoff metadata: {error}");
                continue;
            }
        };
        let path = PendingLoadHandoff::from((*root, agent_id.0.as_str(), remote_id)).0;
        commands.entity(session).insert(HandoffSaved);
        commands.spawn((
            OperationBundle::named("acp.handoff.save"),
            SaveHandoff,
            PendingSaveHandoff {
                path,
                bytes: bytes.into(),
            },
        ));
    }
}

fn apply_save(
    completed: Populated<
        (
            Entity,
            Option<&SaveHandoffOutcome>,
            Option<&WorkerTaskFailed<SaveHandoffOutcome>>,
        ),
        (
            With<SaveHandoff>,
            Or<(
                With<SaveHandoffOutcome>,
                With<WorkerTaskFailed<SaveHandoffOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (operation, outcome, failed) in &completed {
        if let Some(SaveHandoffOutcome(Err(error))) = outcome {
            tracing::warn!("acp: failed to persist handoff metadata: {error}");
        } else if let Some(failed) = failed {
            tracing::warn!("acp: failed to persist handoff metadata: {}", failed.error);
        }
        commands.entity(operation).despawn();
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use bevy_ecs::system::RunSystemOnce;
    use vmux_api::session::AssistantBlock;
    use vmux_ecs::time::TimePlugin as EcsTimePlugin;
    use vmux_test::{Driver, TempDir};

    use super::*;

    struct HandoffFixture {
        app: App,
        directory: TempDir,
    }

    impl HandoffFixture {
        fn new() -> Self {
            let directory = TempDir::new("vmux-acp-handoff").unwrap();
            let mut app = App::new();
            app.add_plugins((
                (
                    bevy_app::TaskPoolPlugin::default(),
                    bevy_time::TimePlugin,
                    EcsTimePlugin,
                    vmux_ecs::OperationPlugin,
                    vmux_job::JobsPlugin,
                ),
                HandoffPlugin,
            ))
            .add_message::<AcpSessionCreated>();
            app.world_mut()
                .spawn(HandoffRoot(directory.path().to_path_buf()));
            app.update();
            Self { app, directory }
        }

        fn path(&self, agent_id: &str, session_id: &str) -> PathBuf {
            PendingLoadHandoff::from((
                &HandoffRoot(self.directory.path().to_path_buf()),
                agent_id,
                session_id,
            ))
            .0
        }

        fn save_and_wait(
            &mut self,
            sid: &str,
            agent_id: &str,
            acp_session_id: &str,
            imported: ImportedConversation,
            messages: Vec<Message>,
        ) {
            let session = self
                .app
                .world_mut()
                .spawn((SessionId(sid.into()), AgentId(agent_id.into()), imported))
                .id();
            for event in HandoffEventBatch::from((session, messages)).0 {
                self.app.world_mut().spawn(event);
            }
            self.app.world_mut().write_message(AcpSessionCreated {
                sid: sid.into(),
                acp_session_id: acp_session_id.into(),
            });
            Driver(&mut self.app)
                .drive_until(Duration::from_secs(5), |world| {
                    world
                        .try_query_filtered::<Entity, With<SaveHandoff>>()
                        .is_none_or(|mut query| query.iter(world).next().is_none())
                })
                .expect("timed out waiting for handoff save");
        }

        fn load_and_wait(
            &mut self,
            agent_id: &str,
            acp_session_id: &str,
        ) -> (Option<ImportedConversation>, Vec<Message>) {
            let session = self
                .app
                .world_mut()
                .spawn((
                    AgentId(agent_id.into()),
                    AcpSessionId(acp_session_id.into()),
                ))
                .id();
            Driver(&mut self.app)
                .drive_until(Duration::from_secs(5), |world| {
                    world
                        .try_query_filtered::<Entity, With<LoadHandoff>>()
                        .is_none_or(|mut query| query.iter(world).next().is_none())
                })
                .expect("timed out waiting for handoff load");
            let imported = self
                .app
                .world()
                .get::<ImportedConversation>(session)
                .cloned();
            let messages = self
                .app
                .world_mut()
                .run_system_once(
                    move |handoffs: Query<
                        (&ChildOf, &vmux_ecs::Order, &MessageContent),
                        With<HandoffEvent>,
                    >| {
                        SessionHandoffMessages::from((session, handoffs.iter())).0
                    },
                )
                .unwrap();
            (imported, messages)
        }

        fn user(text: &str) -> Message {
            Message::from(text)
        }

        fn assistant(text: &str) -> Message {
            Message::Assistant {
                blocks: vec![AssistantBlock::Text(text.to_string())],
            }
        }
    }

    #[test]
    fn private_wire_prompt_keeps_display_prompt_separate() {
        let prompt = String::from(AgentPromptComposition(
            "continue here",
            Some("prior conversation"),
        ));

        assert!(bool::from(AgentPromptEnvelope(&prompt)));
        assert!(prompt.contains("prior conversation"));
        assert!(prompt.ends_with("continue here"));
    }

    #[test]
    fn replay_private_prompt_is_replaced_with_display_prompt() {
        let mut fixture = HandoffFixture::new();
        fixture.save_and_wait(
            "s1",
            "agent",
            "session",
            ImportedConversation {
                source_agent: String::new(),
                source_sid: String::new(),
                truncated: false,
                first_prompt: Some("continue here".into()),
            },
            vec![
                HandoffFixture::user(&String::from(AgentPromptComposition(
                    "continue here",
                    Some("prior conversation"),
                ))),
                HandoffFixture::assistant("done"),
            ],
        );
        let (_, messages) = fixture.load_and_wait("agent", "session");

        assert_eq!(messages[0], HandoffFixture::user("continue here"));
        assert_eq!(messages[1], HandoffFixture::assistant("done"));
    }

    #[test]
    fn replay_sanitizes_every_retried_private_prompt_from_its_own_payload() {
        let mut fixture = HandoffFixture::new();
        fixture.save_and_wait(
            "s2",
            "agent",
            "retry",
            ImportedConversation {
                source_agent: String::new(),
                source_sid: String::new(),
                truncated: false,
                first_prompt: Some("stale sidecar text".into()),
            },
            vec![
                HandoffFixture::user(&String::from(AgentPromptComposition(
                    "first try",
                    Some("prior conversation"),
                ))),
                HandoffFixture::user(&String::from(AgentPromptComposition(
                    "second try",
                    Some("prior conversation"),
                ))),
            ],
        );
        let (_, messages) = fixture.load_and_wait("agent", "retry");

        assert_eq!(
            messages,
            vec![
                HandoffFixture::user("first try"),
                HandoffFixture::user("second try"),
            ]
        );
    }

    #[test]
    fn replay_preserves_plain_prompt_starting_with_private_prefix() {
        let text = "<vmux_handoff_context> ordinary user text";
        let mut fixture = HandoffFixture::new();
        fixture.save_and_wait(
            "s3",
            "agent",
            "plain",
            ImportedConversation {
                source_agent: String::new(),
                source_sid: String::new(),
                truncated: false,
                first_prompt: Some("fallback".into()),
            },
            vec![HandoffFixture::user(text)],
        );
        let (_, messages) = fixture.load_and_wait("agent", "plain");

        assert_eq!(messages, vec![HandoffFixture::user(text)]);
    }

    #[test]
    fn imported_conversation_sidecar_round_trips() {
        let mut fixture = HandoffFixture::new();
        let imported = ImportedConversation {
            source_agent: "Codex".into(),
            source_sid: "cx/1".into(),
            truncated: true,
            first_prompt: Some("continue".into()),
        };
        let expected_messages = vec![
            HandoffFixture::user("fix auth"),
            HandoffFixture::assistant("working"),
        ];

        fixture.save_and_wait(
            "s4",
            "claude/custom",
            "target?1",
            imported.clone(),
            expected_messages.clone(),
        );
        let (loaded, messages) = fixture.load_and_wait("claude/custom", "target?1");

        assert_eq!(loaded, Some(imported));
        assert_eq!(messages, expected_messages);
        assert!(
            fixture
                .path("claude/custom", "target?1")
                .starts_with(fixture.directory.path())
        );
    }

    #[test]
    fn missing_or_malformed_sidecar_is_ignored() {
        let mut fixture = HandoffFixture::new();
        let (missing, missing_messages) = fixture.load_and_wait("claude", "missing");
        assert!(missing.is_none());
        assert!(missing_messages.is_empty());

        let path = fixture.path("claude", "bad");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "not json").unwrap();
        let (bad, bad_messages) = fixture.load_and_wait("claude", "bad");
        assert!(bad.is_none());
        assert!(bad_messages.is_empty());
    }

    #[test]
    fn despawning_session_despawns_pending_load_handoff_via_relationship() {
        let mut fixture = HandoffFixture::new();
        let session = fixture
            .app
            .world_mut()
            .spawn((AgentId("claude".into()), AcpSessionId("acp-1".into())))
            .id();
        let load = fixture
            .app
            .world_mut()
            .spawn(LoadHandoff {
                session,
                agent_id: "claude".into(),
                acp_session_id: AcpSessionId("acp-1".into()),
            })
            .id();
        assert_eq!(
            fixture.app.world().get::<HandoffLoads>(session).unwrap().0,
            vec![load]
        );

        fixture.app.world_mut().despawn(session);
        assert!(fixture.app.world().get_entity(load).is_err());
    }
}
