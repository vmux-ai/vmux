use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use crate::{AcpAgentConfig, AgentSettings};
use bevy_ecs::system::RunSystemOnce;
use vmux_api::chat::ResumeSession;
use vmux_api::open_target::OpenTarget;
use vmux_api::protocol::{AcpProviderSession, ClientMessage};
use vmux_contract::layout::TabLayoutSpawnRequest;
use vmux_contract::session::history::{
    Read as HistoryRead, Received as HistoryReceived, Versions as HistoryVersions,
};
use vmux_contract::session::provider::{
    Capability as CatalogCapability, Entries as ProviderEntries, Entry as ProviderEntry,
    Generation as CatalogGeneration, Opening, Origin as CatalogOrigin, Read as CatalogRead,
    Received as CatalogReceived, Source as CatalogSource, Started as CatalogReadStarted,
};
use vmux_contract::session::surface::{SessionManagerView, SessionView};
use vmux_contract::session::{
    AgentFamily, AgentId, ArchiveRequest, ArchiveState, ConversationAppendReceived, CreateRequest,
    Created, ProviderArchive, ProviderArchiveCompleted, ProviderArchiveWriteRequest, ProviderKind,
    ProviderSession, ProviderSessionId, ProviderSessionKey, Route, RunState, Session, SessionId,
    SnapshotReceived, SourceUpdatedAt, Transcripts,
};
use vmux_ecs::page::PageReady;
use vmux_ecs::time::TimePlugin as EcsTimePlugin;
use vmux_ecs::watch::{
    FileWatch, FileWatchEventKind, FileWatchPlugin, FileWatchSet, WatchMode, Watching,
};
use vmux_ecs::{
    ArchivedAt, CreatedAt, EntityTarget, Loading, PageMetadata, PageOpenRequest, PageOpenTarget,
};
use vmux_job::{WorkerRuntime, WorkerTask};
use vmux_profile::{ActiveProfile, Paths, Profile, ProfileDirectories};
use vmux_session::history::HistoryPlugin;
use vmux_session::provider::ProviderPlugin;
use vmux_transport::{ServiceConnected, ServiceRequest};

use super::catalog::{
    AcpCatalogRead, AcpCatalogReceived, CATALOG_CONCURRENCY, CatalogBinding, CatalogControl,
    CatalogPlugin, CatalogQueued, CatalogStarted,
};
use super::history::HistoryReadPlugin;
use super::import::{ImportPlugin, ProviderResumeStatus};
use super::state::{
    ConversationCursor, ConversationFile, ConversationLoadPending, ConversationLoadRevision,
    ConversationReadOutcome, ConversationRefreshRequested, ConversationRevision,
    ConversationSourceScope, FailedReadRequested, NativeReaders, Runtime, ScanRequested, ScanTask,
    SourceBundle, SourceKind, SourceWatch,
};
use super::watch_state::{
    ConversationTarget, ConversationWatch, ProviderConversationChanged, SourceChange, SourceChanges,
};
use super::*;
use crate::AcpSessionId;
use crate::host::acp::AcpPackageChanged;
use crate::host::acp::installed::{Checked, InstalledAgent};
use crate::host::acp::registry::RegistryAgent;

mod catalog;
mod history;
mod resume;

struct QueuedCatalogFixture {
    app: App,
    agent: Entity,
    profile: Entity,
    source: Entity,
    read: Entity,
    snapshot: Checked,
    _directory: tempfile::TempDir,
}

#[cfg(test)]
impl QueuedCatalogFixture {
    fn new(started: bool) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let paths = Paths::from((Profile::from("test"), directory.path().join("data")));
        let settings = AgentSettings {
            acp: vec![AcpAgentConfig {
                id: "agent".into(),
                name: "Agent".into(),
                command: "configured-fallback".into(),
                args: Vec::new(),
                env: Vec::new(),
                cwd: None,
                version: None,
            }],
            ..Default::default()
        };
        let mut app = App::new();
        app.add_plugins((
            (
                bevy_app::TaskPoolPlugin::default(),
                bevy_time::TimePlugin,
                EcsTimePlugin,
            ),
            ProviderPlugin,
            CatalogPlugin,
        ));
        app.world_mut().spawn(settings);
        app.world_mut().spawn((SessionManagerView, PageReady));
        app.world_mut().spawn(ServiceConnected);
        let profile = app
            .world_mut()
            .spawn((
                Name::new("Test"),
                ActiveProfile(Profile::from("test")),
                ProfileDirectories(paths.clone()),
            ))
            .id();
        let catalog = app.world_mut().spawn_empty().id();
        let snapshot = Checked::from((profile, paths.data.join("agents"), catalog, 1));
        for index in 0..CATALOG_CONCURRENCY {
            let id = format!("blocker-{index}");
            let agent = app
                .world_mut()
                .spawn((
                    RegistryAgent::test(&id, &id, None),
                    InstalledAgent,
                    snapshot.clone(),
                ))
                .id();
            let source = app
                .world_mut()
                .spawn((
                    CatalogSource,
                    CatalogOrigin::Acp,
                    CatalogGeneration(1),
                    CatalogCapability::Pending,
                    AgentId(id),
                    Name::new("Blocker"),
                ))
                .id();
            let operation = app
                .world_mut()
                .spawn((
                    AcpCatalogRead,
                    CatalogBinding { agent },
                    snapshot.clone(),
                    CatalogRead {
                        generation: 1,
                        wire_id: index as u64 + 1,
                    },
                    vmux_ecs::OperationBundle::try_new("fixture.blocking.catalog")
                        .unwrap()
                        .running(),
                    CatalogStarted(Instant::now()),
                    ChildOf(source),
                ))
                .id();
            app.world_mut()
                .entity_mut(source)
                .insert(EntityTarget::<CatalogRead>::new(operation));
        }
        let agent = app
            .world_mut()
            .spawn((
                RegistryAgent::test("agent", "Agent", None),
                InstalledAgent,
                snapshot.clone(),
            ))
            .id();
        let source = app
            .world_mut()
            .spawn((
                CatalogSource,
                CatalogOrigin::Acp,
                CatalogGeneration(1),
                CatalogCapability::Pending,
                AgentId("agent".into()),
                Name::new("Agent"),
            ))
            .id();
        let read = app
            .world_mut()
            .spawn((
                AcpCatalogRead,
                CatalogBinding { agent },
                snapshot.clone(),
                CatalogRead {
                    generation: 1,
                    wire_id: 99,
                },
                vmux_ecs::OperationBundle::try_new("fixture.queued.catalog").unwrap(),
                ChildOf(source),
            ))
            .id();
        if started {
            app.world_mut().entity_mut(read).insert((
                vmux_ecs::OperationState::Running,
                CatalogStarted(Instant::now()),
            ));
        } else {
            app.world_mut().entity_mut(read).insert(CatalogQueued(
                ClientMessage::ListAcpSessions {
                    request_id: 99,
                    agent_id: "agent".into(),
                    agent_name: "Agent".into(),
                    command: "old-installed".into(),
                    args: Vec::new(),
                    env: Vec::new(),
                    cwd: directory.path().to_string_lossy().into_owned(),
                },
            ));
        }
        app.world_mut()
            .entity_mut(source)
            .insert(EntityTarget::<CatalogRead>::new(read));
        Self {
            app,
            agent,
            profile,
            source,
            read,
            snapshot,
            _directory: directory,
        }
    }

    fn response(&mut self) {
        self.app.world_mut().write_message(AcpCatalogReceived {
            request_id: 99,
            agent_id: "agent".into(),
            agent_name: "Agent".into(),
            supported: true,
            sessions: Vec::new(),
            error: None,
        });
    }
}

struct ImportFixture {
    app: App,
    entry: Entity,
    created: Arc<Mutex<Vec<(Entity, usize)>>>,
}

impl ImportFixture {
    fn new(cwd: PathBuf) -> Self {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            vmux_session::DomainPlugin,
            ImportPlugin,
        ));
        let created = Arc::new(Mutex::new(Vec::new()));
        let observed = created.clone();
        app.add_observer(move |event: On<Created>, world: &World| {
            observed.lock().unwrap().push((
                event.entity,
                world.resource::<Messages<PageOpenRequest>>().len(),
            ));
        });
        let source = app
            .world_mut()
            .spawn(SourceBundle::from(SourceKind::Codex))
            .id();
        let operation = app
            .world_mut()
            .spawn((
                CatalogRead {
                    generation: 1,
                    wire_id: 0,
                },
                ChildOf(source),
                vmux_ecs::OperationBundle::try_new("provider catalog")
                    .unwrap()
                    .running(),
            ))
            .id();
        app.world_mut().entity_mut(source).insert((
            CatalogGeneration(1),
            EntityTarget::<CatalogRead>::new(operation),
        ));
        app.world_mut().write_message(CatalogReceived {
            operation,
            supported: true,
            result: Ok(vec![ProviderSession {
                kind: "acp:codex".into(),
                sid: "provider-session".into(),
                agent: "codex".into(),
                name: "Provider task".into(),
                cwd: cwd.to_string_lossy().into_owned(),
                created_at: 100,
                updated_at: 200,
                conversation_title: "Provider task".into(),
                ..Default::default()
            }]),
        });
        app.update();
        let entry = app
            .world_mut()
            .query_filtered::<Entity, With<ProviderEntry>>()
            .single(app.world())
            .unwrap();
        Self {
            app,
            entry,
            created,
        }
    }

    fn origin(&mut self) -> Entity {
        let stack = self.app.world_mut().spawn_empty().id();
        self.app.world_mut().spawn(ChildOf(stack)).id()
    }

    fn open(&mut self, webview: Entity, open: Option<OpenTarget>) {
        self.app.world_mut().trigger(vmux_ecs::UiEvent {
            page: webview,
            payload: ResumeSession {
                kind: "acp:codex".into(),
                sid: "provider-session".into(),
                cwd: String::new(),
                open,
            },
        });
    }

    fn pages(&mut self) -> Vec<PageOpenRequest> {
        self.app
            .world_mut()
            .resource_mut::<Messages<PageOpenRequest>>()
            .drain()
            .collect()
    }
}

struct CatalogFixture {
    app: App,
}

impl CatalogFixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            EcsTimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            ProviderPlugin,
            HistoryPlugin,
        ))
        .add_message::<ArchiveRequest>()
        .add_plugins(ExternalPlugin);
        Self { app }
    }

    fn receive(&mut self, kind: SourceKind, sessions: Vec<ProviderSession>) {
        let source = self.app.world_mut().spawn(SourceBundle::from(kind)).id();
        let operation = self
            .app
            .world_mut()
            .spawn((
                CatalogRead {
                    generation: 1,
                    wire_id: 0,
                },
                CatalogReadStarted(Instant::now()),
                vmux_ecs::OperationBundle::try_new("provider catalog")
                    .unwrap()
                    .running(),
                ChildOf(source),
            ))
            .id();
        self.app.world_mut().entity_mut(source).insert((
            CatalogGeneration(1),
            EntityTarget::<CatalogRead>::new(operation),
        ));
        self.app.world_mut().write_message(CatalogReceived {
            operation,
            supported: true,
            result: Ok(sessions),
        });
    }
}
