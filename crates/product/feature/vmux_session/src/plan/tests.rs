use std::path::PathBuf;
use vmux_ecs::time::TimePlugin;

use bevy_app::App;
use bevy_ecs::message::Messages;
use vmux_api::session::{
    PlanEntryUpdate, PlanItemPriority, PlanItemStatus, PlanSummary, SessionId,
};

use super::{
    Plan, PlanCommitted, PlanId, PlanItem, PlanProjection, PlanRevision, PlanSource,
    PlanUpdateReceived,
};
use crate::{AgentId, CreateRequest, DomainPlugin, Session};

struct PlanFixture {
    app: App,
    session_id: SessionId,
}

impl PlanFixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((TimePlugin, vmux_ecs::OperationPlugin, DomainPlugin));
        let session_id = SessionId("session-plan-1".to_string());
        app.world_mut().write_message(CreateRequest::with_id(
            session_id.clone(),
            "Plan Test",
            "",
            PathBuf::from("/tmp/work"),
            Some(AgentId("codex".to_string())),
        ));
        app.update();
        Self { app, session_id }
    }

    fn send(&mut self, generation: u64, entries: Vec<PlanEntryUpdate>) {
        self.app.world_mut().write_message(PlanUpdateReceived {
            session: self.session_id.clone(),
            generation,
            source: PlanSource {
                provider: "acp:codex".to_string(),
                conversation_id: "conv-1".to_string(),
                agent_scope: "root".to_string(),
            },
            entries,
        });
        self.app.update();
    }

    fn summary(&mut self) -> Option<PlanSummary> {
        let world = self.app.world_mut();
        let mut query = world.query::<(&SessionId, Option<&PlanSummary>)>();
        query
            .iter(world)
            .find(|(id, _)| id.0 == self.session_id.0)
            .and_then(|(_, summary)| summary.cloned())
    }

    fn committed(&mut self) -> Vec<PlanCommitted> {
        self.app
            .world_mut()
            .resource_mut::<Messages<PlanCommitted>>()
            .drain()
            .collect()
    }

    fn plan_count(&mut self) -> usize {
        let world = self.app.world_mut();
        let mut query = world.query::<&Plan>();
        query.iter(world).count()
    }

    fn item_count(&mut self) -> usize {
        let world = self.app.world_mut();
        let mut query = world.query::<&PlanItem>();
        query.iter(world).count()
    }
}

fn entry(content: &str, status: PlanItemStatus) -> PlanEntryUpdate {
    PlanEntryUpdate {
        content: content.to_string(),
        status,
        priority: Some(PlanItemPriority::Medium),
        source_item_id: None,
    }
}

#[test]
fn structured_updates_replace_atomically_ignore_noops_and_clear_on_empty() {
    let mut fixture = PlanFixture::new();
    fixture.send(
        1,
        vec![
            entry("  Explore codebase  ", PlanItemStatus::Completed),
            entry("   ", PlanItemStatus::Pending),
            entry("Implement plan", PlanItemStatus::InProgress),
            entry("Run tests", PlanItemStatus::Pending),
        ],
    );
    let summary = fixture.summary().expect("plan summary should exist");
    assert_eq!(summary.revision, 1);
    assert_eq!(summary.completed, 1);
    assert_eq!(summary.total, 3);
    assert_eq!(summary.current_item.as_deref(), Some("Implement plan"));
    assert_eq!(fixture.plan_count(), 1);
    assert_eq!(fixture.item_count(), 3);
    assert_eq!(
        fixture.committed(),
        vec![PlanCommitted {
            session: fixture.session_id.clone(),
            revision: 1,
            cleared: false,
        }]
    );

    fixture.send(
        1,
        vec![
            entry("Explore codebase", PlanItemStatus::Completed),
            entry("Implement plan", PlanItemStatus::InProgress),
            entry("Run tests", PlanItemStatus::Pending),
        ],
    );
    assert!(fixture.committed().is_empty());
    assert_eq!(fixture.summary().unwrap().revision, 1);

    fixture.send(
        1,
        vec![
            entry("Explore codebase", PlanItemStatus::Completed),
            entry("Implement plan", PlanItemStatus::Completed),
            entry("Run tests", PlanItemStatus::InProgress),
        ],
    );
    let updated = fixture.summary().expect("updated summary");
    assert_eq!(updated.revision, 2);
    assert_eq!(updated.completed, 2);
    assert_eq!(updated.total, 3);
    assert_eq!(updated.current_item.as_deref(), Some("Run tests"));
    assert_eq!(fixture.item_count(), 3);
    assert_eq!(fixture.committed().len(), 1);

    fixture.send(1, Vec::new());
    assert!(fixture.summary().is_none());
    assert_eq!(fixture.plan_count(), 0);
    assert_eq!(fixture.item_count(), 0);
    assert_eq!(
        fixture.committed(),
        vec![PlanCommitted {
            session: fixture.session_id.clone(),
            revision: 0,
            cleared: true,
        }]
    );
}

#[test]
fn stale_runtime_generation_updates_are_rejected() {
    let mut fixture = PlanFixture::new();
    fixture.send(5, vec![entry("Current work", PlanItemStatus::InProgress)]);
    assert_eq!(fixture.summary().unwrap().revision, 1);
    fixture.committed();

    fixture.send(4, vec![entry("Stale work", PlanItemStatus::Pending)]);
    assert!(fixture.committed().is_empty());
    let summary = fixture.summary().unwrap();
    assert_eq!(summary.revision, 1);
    assert_eq!(summary.current_item.as_deref(), Some("Current work"));

    fixture.send(6, vec![entry("New generation", PlanItemStatus::Completed)]);
    let next = fixture.summary().unwrap();
    assert_eq!(next.revision, 2);
    assert_eq!(next.completed, 1);
    assert_eq!(next.total, 1);
    assert_eq!(next.current_item, None);
}

#[test]
fn projection_and_derived_summary_survive_session_plan_entity_restoration() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, vmux_ecs::OperationPlugin, DomainPlugin));
    let session_id = SessionId("restored-session".to_string());
    let session = app
        .world_mut()
        .spawn((
            Session,
            session_id.clone(),
            bevy_ecs::name::Name::new("Restored"),
        ))
        .id();
    let plan = app
        .world_mut()
        .spawn((
            Plan,
            PlanId("plan:restored-session".to_string()),
            PlanRevision(3),
            vmux_ecs::UpdatedAt(12345),
            PlanSource {
                provider: "acp:claude".to_string(),
                conversation_id: "c-1".to_string(),
                agent_scope: "root".to_string(),
            },
            bevy_ecs::hierarchy::ChildOf(session),
        ))
        .id();
    app.world_mut().spawn((
        PlanItem,
        super::PlanItemId("i-2".to_string()),
        bevy_ecs::name::Name::new("Second"),
        vmux_ecs::Order(1),
        PlanItemStatus::InProgress,
        bevy_ecs::hierarchy::ChildOf(plan),
    ));
    app.world_mut().spawn((
        PlanItem,
        super::PlanItemId("i-1".to_string()),
        bevy_ecs::name::Name::new("First"),
        vmux_ecs::Order(0),
        PlanItemStatus::Completed,
        bevy_ecs::hierarchy::ChildOf(plan),
    ));
    app.update();

    let summary = app.world().get::<PlanSummary>(session).cloned().unwrap();
    assert_eq!(summary.revision, 3);
    assert_eq!(summary.completed, 1);
    assert_eq!(summary.total, 2);
    assert_eq!(summary.current_item.as_deref(), Some("Second"));

    let mut state = bevy_ecs::system::SystemState::<PlanProjection>::new(app.world_mut());
    let projection = state.get(app.world()).unwrap();
    let snapshot = projection.snapshot("restored-session").unwrap();
    assert_eq!(snapshot.revision, 3);
    assert_eq!(snapshot.items.len(), 2);
    assert_eq!(snapshot.items[0].content, "First");
    assert_eq!(snapshot.items[1].content, "Second");
}

#[test]
fn same_frame_updates_coalesce_without_duplicate_plans_or_items() {
    let mut fixture = PlanFixture::new();
    for entries in [
        vec![entry("Step 1", PlanItemStatus::InProgress)],
        vec![
            entry("Step 1", PlanItemStatus::Completed),
            entry("Step 2", PlanItemStatus::InProgress),
        ],
    ] {
        fixture.app.world_mut().write_message(PlanUpdateReceived {
            session: fixture.session_id.clone(),
            generation: 1,
            source: PlanSource {
                provider: "acp:codex".to_string(),
                conversation_id: "conv-1".to_string(),
                agent_scope: "root".to_string(),
            },
            entries,
        });
    }
    fixture.app.update();
    assert_eq!(fixture.plan_count(), 1);
    assert_eq!(fixture.item_count(), 2);
    let summary = fixture.summary().unwrap();
    assert_eq!(summary.revision, 1);
    assert_eq!(summary.completed, 1);
    assert_eq!(summary.total, 2);

    for entries in [
        vec![entry("Intermediate", PlanItemStatus::Pending)],
        vec![entry("Final", PlanItemStatus::Completed)],
    ] {
        fixture.app.world_mut().write_message(PlanUpdateReceived {
            session: fixture.session_id.clone(),
            generation: 2,
            source: PlanSource {
                provider: "acp:codex".to_string(),
                conversation_id: "conv-1".to_string(),
                agent_scope: "root".to_string(),
            },
            entries,
        });
    }
    fixture.app.update();
    assert_eq!(fixture.plan_count(), 1);
    assert_eq!(fixture.item_count(), 1);
    let summary = fixture.summary().unwrap();
    assert_eq!(summary.revision, 2);
    assert_eq!(summary.completed, 1);
    assert_eq!(summary.total, 1);
}

#[cfg(feature = "app")]
#[test]
fn service_reconnect_resets_runtime_binding_for_generation_one() {
    let mut fixture = PlanFixture::new();
    fixture.send(5, vec![entry("Before restart", PlanItemStatus::InProgress)]);
    assert_eq!(fixture.summary().unwrap().revision, 1);
    fixture.committed();

    fixture
        .app
        .world_mut()
        .spawn(vmux_ecs::service::ServiceConnected);
    fixture.send(1, vec![entry("After restart", PlanItemStatus::Completed)]);
    let summary = fixture.summary().unwrap();
    assert_eq!(summary.revision, 2);
    assert_eq!(summary.completed, 1);
    assert_eq!(summary.total, 1);
    assert_eq!(fixture.committed().len(), 1);
}
