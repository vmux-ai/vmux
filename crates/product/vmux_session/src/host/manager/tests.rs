use std::collections::HashSet;
use std::slice;

use super::super::manager_fixture::ManagerFixture;
use super::*;
use crate::event::{SessionRepositories, SessionRepository};
use crate::manager::{UpdatedComparison, UpdatedFilter};

#[test]
fn project_activity_filters_include_nested_work_and_exclude_stale_terminal_and_sibling_projects() {
    let now = vmux_ecs::UnixMillis::now().0;
    let stages = vec![
        StageSummary {
            id: "active".to_string(),
            ..Default::default()
        },
        StageSummary {
            id: "queued".to_string(),
            ..Default::default()
        },
        StageSummary {
            id: "done".to_string(),
            terminal: true,
            ..Default::default()
        },
    ];
    let mut sessions = Vec::new();
    for (id, stage, cwd, activated) in [
        ("active", "active", "/work/repo/src", now),
        ("queued", "queued", "/work/repo/.worktrees/task", now),
        (
            "stale",
            "active",
            "/work/repo",
            now - 4 * 24 * 60 * 60 * 1_000,
        ),
        ("done", "done", "/work/repo", now),
        ("sibling", "active", "/work/repo-other", now),
    ] {
        sessions.push(SessionSummary {
            id: id.to_string(),
            stage: stage.to_string(),
            cwd: cwd.to_string(),
            runtime: "idle".to_string(),
            last_activated_at: activated,
            ..Default::default()
        });
    }
    let groups = Vec::from(CatalogGroups {
        stages: &stages,
        sessions: &sessions,
        search: "",
    });
    let filters = [
        SessionFilter::Project("/work/repo".to_string()),
        SessionFilter::Current,
    ];
    let filtered = Vec::from(FilteredGroups {
        groups: &groups,
        filters: &filters,
        repositories: &SessionRepositories::default(),
    });
    let ids = filtered
        .iter()
        .flat_map(|group| group.sessions.iter().map(|session| session.id.as_str()))
        .collect::<HashSet<_>>();
    assert_eq!(ids, HashSet::from(["active", "queued"]));
}

#[test]
fn session_without_stage_definition_remains_visible() {
    let session = SessionSummary {
        id: "session-1".into(),
        name: "Task".into(),
        stage: "active".into(),
        ..Default::default()
    };

    let groups = Vec::from(CatalogGroups {
        stages: &[],
        sessions: slice::from_ref(&session),
        search: "",
    });

    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].stage.id, "active");
    assert_eq!(groups[0].sessions, vec![session]);
}

#[test]
fn stale_session_moves_out_of_its_persisted_stage() {
    let stages = vec![StageSummary {
        id: "in_progress".into(),
        name: "session-stage-active".into(),
        order: 10,
        terminal: false,
    }];
    let session = SessionSummary {
        id: "session-1".into(),
        stage: "in_progress".into(),
        runtime: "idle".into(),
        last_activated_at: vmux_ecs::UnixMillis::now().0
            - (SessionSummaryProjection::STALE_AFTER as i64 * 1_000),
        ..Default::default()
    };

    let groups = Vec::from(CatalogGroups {
        stages: &stages,
        sessions: slice::from_ref(&session),
        search: "",
    });
    let active = groups
        .iter()
        .find(|group| group.stage.id == "in_progress")
        .unwrap();
    let stale = groups
        .iter()
        .find(|group| group.stage.id == "stale")
        .unwrap();

    assert!(active.sessions.is_empty());
    assert_eq!(stale.sessions, vec![session]);
}

#[test]
fn stage_and_updated_filters_compose() {
    let recent = SessionSummary {
        id: "recent".into(),
        stage: "in_progress".into(),
        last_activated_at: 200,
        ..Default::default()
    };
    let old = SessionSummary {
        id: "old".into(),
        stage: "in_progress".into(),
        last_activated_at: 50,
        ..Default::default()
    };
    let done = SessionSummary {
        id: "done".into(),
        stage: "done".into(),
        last_activated_at: 200,
        ..Default::default()
    };
    let groups = vec![
        StageGroup {
            stage: StageSummary {
                id: "in_progress".into(),
                ..Default::default()
            },
            sessions: vec![recent.clone(), old],
        },
        StageGroup {
            stage: StageSummary {
                id: "done".into(),
                ..Default::default()
            },
            sessions: vec![done],
        },
    ];
    let filters = vec![
        SessionFilter::Stage("in_progress".into()),
        SessionFilter::Updated(UpdatedFilter {
            comparison: UpdatedComparison::OnOrAfter,
            threshold: 100,
            value_label: String::new(),
        }),
    ];

    let filtered = Vec::from(FilteredGroups {
        groups: &groups,
        filters: &filters,
        repositories: &SessionRepositories::default(),
    });

    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].sessions, vec![recent]);
}

#[test]
fn agent_and_project_filters_compose() {
    let codex = SessionSummary {
        id: "codex".into(),
        stage: "in_progress".into(),
        agent_name: "Codex".into(),
        ..Default::default()
    };
    let claude = SessionSummary {
        id: "claude".into(),
        stage: "in_progress".into(),
        agent_name: "Claude".into(),
        ..Default::default()
    };
    let groups = vec![StageGroup {
        stage: StageSummary {
            id: "in_progress".into(),
            ..Default::default()
        },
        sessions: vec![codex.clone(), claude],
    }];
    let filters = vec![
        SessionFilter::Agent("Codex".into()),
        SessionFilter::Project("vmux".into()),
    ];
    let repositories = SessionRepositories {
        ready: true,
        sessions: vec![SessionRepository {
            id: "codex".into(),
            project: "vmux".into(),
            ..Default::default()
        }],
    };

    let filtered = Vec::from(FilteredGroups {
        groups: &groups,
        filters: &filters,
        repositories: &repositories,
    });

    assert_eq!(filtered[0].sessions, vec![codex]);
}

#[test]
fn inbox_excludes_terminal_stages() {
    let active = StageGroup {
        stage: StageSummary {
            id: "in_progress".into(),
            terminal: false,
            ..Default::default()
        },
        sessions: vec![SessionSummary {
            id: "active".into(),
            ..Default::default()
        }],
    };
    let completed = StageGroup {
        stage: StageSummary {
            id: "done".into(),
            terminal: true,
            ..Default::default()
        },
        sessions: vec![SessionSummary {
            id: "completed".into(),
            ..Default::default()
        }],
    };

    let inbox = Vec::from(InboxGroups(&[active.clone(), completed]));

    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].stage.id, active.stage.id);
    assert_eq!(inbox[0].sessions, active.sessions);
}

#[test]
fn provider_probe_keeps_live_native_rows_without_replaying_catalog_snapshots() {
    let mut fixture = ManagerFixture::new();
    let now = vmux_ecs::UnixMillis::now().0;
    let source = fixture
        .app
        .world_mut()
        .spawn((
            crate::provider::Source,
            crate::provider::Origin::Native,
            crate::provider::Capability::Supported,
            crate::provider::Generation(0),
            crate::AgentId("codex".into()),
            Name::new("Codex"),
        ))
        .id();
    let entry = fixture
        .app
        .world_mut()
        .spawn((
            crate::provider::Entry,
            ChildOf(source),
            crate::ProviderKind("native:codex".into()),
            crate::ProviderSessionId("p".into()),
            crate::AgentId("codex".into()),
            Name::new("Original"),
            vmux_ecs::Description::default(),
            vmux_ecs::Cwd(fixture.directory.path().to_path_buf()),
            vmux_ecs::CreatedAt(1),
            crate::SourceUpdatedAt(now),
            crate::provider::ConversationTitle::default(),
            crate::provider::LastPrompt::default(),
        ))
        .id();
    fixture.update();
    fixture.app.world_mut().spawn((
        crate::provider::Source,
        crate::provider::Origin::Acp,
        crate::provider::Capability::Unprobed,
        crate::provider::Generation(0),
        crate::AgentId("codex".into()),
        Name::new("Codex ACP"),
    ));
    fixture
        .app
        .world_mut()
        .entity_mut(entry)
        .insert(Name::new("Fresh native title"));
    let state = fixture.update();
    assert!(!state.loading);
    assert_eq!(
        state
            .snapshot
            .sessions
            .iter()
            .map(|row| row.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Fresh native title"]
    );
    fixture.input(ManagerSelectionChanged {
        id: "native:codex:p".into(),
        selected: true,
    });
    assert_eq!(
        fixture.state().selected_ids,
        HashSet::from(["native:codex:p".to_string()])
    );
    fixture.app.world_mut().entity_mut(source).despawn();
    assert!(fixture.update().snapshot.sessions.is_empty());
}

#[test]
fn filter_and_selection_project_in_the_input_frame_without_page_readiness() {
    let mut fixture = ManagerFixture::new();
    fixture.session("first", "Alpha task", vmux_ecs::UnixMillis::now().0);
    fixture.session("second", "Beta task", vmux_ecs::UnixMillis::now().0);
    fixture.update();
    fixture.input(ManagerSelectionChanged {
        id: "first".into(),
        selected: true,
    });
    assert_eq!(
        fixture.state().selected_ids,
        HashSet::from(["first".to_string()])
    );
    fixture.input(ManagerQueryChanged {
        query: "Beta".into(),
    });
    let state = fixture.state();
    assert_eq!(state.visible_ids, HashSet::from(["second".to_string()]));
    assert!(state.selected_ids.is_empty());
}

#[test]
fn manager_membership_derives_directly_from_canonical_sessions() {
    let mut fixture = ManagerFixture::new();
    fixture.session("actual", "Canonical task", vmux_ecs::UnixMillis::now().0);
    fixture.update();
    fixture.input(ManagerQueryChanged {
        query: String::new(),
    });
    assert_eq!(
        fixture.state().visible_ids,
        HashSet::from(["actual".to_string()])
    );
}

#[test]
fn provider_promotion_preserves_order_and_logical_selection() {
    let mut fixture = ManagerFixture::new();
    let now = vmux_ecs::UnixMillis::now().0;
    fixture.session("other", "Other", now);
    let source = fixture
        .app
        .world_mut()
        .spawn((
            crate::provider::Source,
            crate::provider::Origin::Native,
            crate::provider::Capability::Supported,
            crate::provider::Generation(0),
            crate::AgentId("codex".into()),
            Name::new("Codex"),
        ))
        .id();
    fixture.app.world_mut().spawn((
        crate::provider::Entry,
        ChildOf(source),
        crate::ProviderKind("native:codex".into()),
        crate::ProviderSessionId("p".into()),
        crate::AgentId("codex".into()),
        Name::new("Provider task"),
        vmux_ecs::Description::default(),
        vmux_ecs::Cwd(fixture.directory.path().to_path_buf()),
        vmux_ecs::CreatedAt(1),
        crate::SourceUpdatedAt(now - 1),
        crate::provider::ConversationTitle::default(),
        crate::provider::LastPrompt::default(),
    ));
    fixture.update();
    fixture.input(ManagerSelectionChanged {
        id: "native:codex:p".into(),
        selected: true,
    });
    let managed = fixture.session("managed", "Imported task", now + 1);
    fixture.app.world_mut().entity_mut(managed).insert((
        crate::ProviderKind("acp:codex".into()),
        crate::ProviderSessionId("p".into()),
    ));
    let state = fixture.update();
    assert_eq!(
        state
            .snapshot
            .sessions
            .iter()
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>(),
        vec!["other", "managed"]
    );
    assert_eq!(state.selected_ids, HashSet::from(["managed".to_string()]));
}
