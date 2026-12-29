use super::*;
use bevy_ecs::system::RunSystemOnce;
use vmux_ecs::EntityTarget;
use vmux_ecs::time::TimePlugin;

struct Fixture {
    app: App,
    file: Entity,
}

impl Fixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((TimePlugin, vmux_ecs::OperationPlugin, ApprovalPlugin));
        app.update();
        let file = app
            .world_mut()
            .query_filtered::<Entity, With<File>>()
            .single(app.world())
            .unwrap();
        Self { app, file }
    }

    fn session(&mut self, agent: &str, cwd: &str) -> Entity {
        let session = self
            .app
            .world_mut()
            .spawn((Session, AgentId(agent.into()), Cwd(cwd.into())))
            .id();
        self.app.update();
        session
    }

    fn remember(&mut self, session: Entity, tool: &str) {
        let agent = self.app.world().get::<AgentId>(session).unwrap().clone();
        let cwd = self.app.world().get::<Cwd>(session).unwrap().clone();
        self.app.world_mut().write_message(Remember {
            file: self.file,
            session,
            agent,
            cwd,
            tool: tool.into(),
        });
        self.app.update();
    }

    fn resolve(&mut self, session: Entity, repository: Option<&str>, directory: Option<&str>) {
        let operations: Vec<_> = self
            .app
            .world_mut()
            .query::<(Entity, &PendingScope)>()
            .iter(self.app.world())
            .filter(|(_, request)| request.session == session)
            .map(|(entity, _)| entity)
            .collect();
        for operation in operations {
            self.app.world_mut().write_message(Scoped {
                operation,
                repository: repository.map(PathBuf::from),
                directory: directory.map(PathBuf::from),
            });
        }
        self.app.update();
    }

    fn allows(&mut self, session: Entity, tool: &str) -> bool {
        let key = String::from(GrantKey(tool));
        if key.is_empty() {
            return false;
        }
        let world = self.app.world();
        let (Some(agent), Some(cwd), Some(grants)) = (
            world.get::<AgentId>(session),
            world.get::<Cwd>(session),
            world.get::<SessionGrantKeys>(session),
        ) else {
            return false;
        };
        grants.agent == agent.0 && grants.cwd == cwd.0 && grants.keys.contains(&key)
    }

    fn count(&mut self) -> usize {
        self.app
            .world_mut()
            .query_filtered::<Entity, With<Grant>>()
            .iter(self.app.world())
            .count()
    }
}

#[test]
fn requester_removal_between_receipt_validation_and_materialization_keeps_only_durable_grants() {
    for repository in [Some("/repo"), None] {
        let mut fixture = Fixture::new();
        let session = fixture.session("claude", "/repo/project");
        fixture.remember(session, "bash");
        fixture.app.add_systems(
            Update,
            (move |mut commands: Commands| {
                commands.entity(session).try_despawn();
            })
            .after(receive)
            .before(materialize),
        );
        fixture.resolve(session, repository, None);
        assert!(fixture.app.world().get_entity(session).is_err());
        assert_eq!(fixture.count(), usize::from(repository.is_some()));
        let scopes: Vec<_> = fixture
            .app
            .world_mut()
            .query::<&Scope>()
            .iter(fixture.app.world())
            .map(|scope| scope.session)
            .collect();
        assert!(scopes.iter().all(Option::is_none));
        if repository.is_some() {
            let survivor = fixture.session("claude", "/repo/other");
            fixture.resolve(survivor, repository, None);
            assert!(fixture.allows(survivor, "bash"));
        }
    }
}

#[test]
fn consent_receipt_cannot_retire_a_later_scope_receipt_in_the_same_batch() {
    let mut fixture = Fixture::new();
    let session = fixture.session("claude", "/repo/project");
    let pending = fixture.app.world().get::<Pending>(session).unwrap().0;
    fixture.remember(session, "bash");
    let consent = fixture
        .app
        .world_mut()
        .query::<(Entity, &PendingScope)>()
        .iter(fixture.app.world())
        .find_map(|(entity, request)| {
            (request.consent && request.session == session).then_some(entity)
        })
        .unwrap();
    for (operation, directory) in [(consent, "/repo/consented"), (pending, "/repo/current")] {
        fixture.app.world_mut().write_message(Scoped {
            operation,
            repository: Some(directory.into()),
            directory: None,
        });
    }
    fixture.app.update();
    assert_eq!(
        fixture.app.world().get::<OperationState>(pending),
        Some(&OperationState::Succeeded)
    );
    assert_eq!(
        fixture.app.world().get::<OperationState>(consent),
        Some(&OperationState::Succeeded)
    );
    assert!(!fixture.allows(session, "bash"));
    let matching = fixture.session("claude", "/repo/consented/subdir");
    fixture.resolve(matching, Some("/repo/consented"), None);
    assert!(fixture.allows(matching, "bash"));
}

#[test]
fn save_acknowledgment_preserves_grants_created_after_its_captured_revision() {
    let mut fixture = Fixture::new();
    let session = fixture.session("claude", "/repo/project");
    fixture.resolve(session, Some("/repo"), None);
    fixture.remember(session, "bash");
    fixture.resolve(session, Some("/repo"), None);
    let revision = fixture.app.world().get::<Revision>(fixture.file).unwrap().0;
    let operation = fixture
        .app
        .world_mut()
        .spawn((
            OperationBundle::try_new("approval.write")
                .unwrap()
                .running(),
            EntityTarget::<File>::new(fixture.file),
            BaseRevision(revision),
        ))
        .id();
    fixture
        .app
        .world_mut()
        .get_mut::<File>(fixture.file)
        .unwrap()
        .write = Some(operation);
    fixture.remember(session, "read");
    fixture.resolve(session, Some("/repo"), None);
    fixture.app.world_mut().write_message(Saved {
        file: fixture.file,
        operation,
        revision,
        fingerprint: Some(7),
        result: Ok(()),
    });
    fixture.app.world_mut().run_schedule(Reconcile);
    assert!(fixture.allows(session, "bash"));
    assert!(fixture.allows(session, "read"));
    let rules: Vec<_> = fixture
        .app
        .world_mut()
        .query_filtered::<(&Name, Has<Explicit>), With<Grant>>()
        .iter(fixture.app.world())
        .map(|(name, explicit)| (name.as_str().to_string(), explicit))
        .collect();
    assert_eq!(rules.len(), 2);
    assert!(rules.contains(&("bash".into(), false)));
    assert!(rules.contains(&("read".into(), true)));
    assert_eq!(
        fixture
            .app
            .world()
            .get::<BaseRevision>(fixture.file)
            .unwrap()
            .0,
        revision
    );
}

#[test]
fn shared_repository_grants_keep_agent_aliases_and_other_scopes_isolated() {
    let mut fixture = Fixture::new();
    let first = fixture.session("codex-acp", "/project-a");
    fixture.remember(first, "mcp__vmux__run");
    fixture.resolve(first, Some("/repository-a"), Some("/project-a"));
    let sibling = fixture.session("CODEX-ACP", "/project-b");
    fixture.resolve(sibling, Some("/repository-a"), Some("/project-b"));
    let alias = fixture.session("codex", "/project-a");
    fixture.resolve(alias, Some("/repository-a"), Some("/project-a"));
    let other = fixture.session("codex-acp", "/project-c");
    fixture.resolve(other, Some("/repository-b"), Some("/project-c"));
    assert!(fixture.allows(first, "mcp.vmux.run"));
    assert!(fixture.allows(sibling, "mcp-vmux-run"));
    assert!(!fixture.allows(alias, "mcp.vmux.run"));
    assert!(!fixture.allows(other, "mcp.vmux.run"));
    assert!(!fixture.allows(first, "mcp.vmux.open_file"));
    assert_eq!(fixture.count(), 1);
}

#[test]
fn accepted_permission_is_immediate_only_for_its_captured_session_context() {
    let mut fixture = Fixture::new();
    let session = fixture.session("one", "/project-a");
    let other = fixture.session("one", "/project-a");
    fixture.remember(session, "execute command");
    assert!(fixture.allows(session, "execute_command"));
    assert!(!fixture.allows(other, "execute_command"));
    fixture
        .app
        .world_mut()
        .entity_mut(session)
        .insert(AgentId("two".into()));
    assert!(!fixture.allows(session, "execute_command"));
    fixture.resolve(session, Some("/repository-a"), Some("/project-a"));
    assert!(!fixture.allows(session, "execute_command"));
    fixture.resolve(other, Some("/repository-a"), Some("/project-a"));
    assert!(fixture.allows(other, "execute_command"));
}

#[test]
fn accepted_grant_survives_requester_removal_and_coalesces_duplicates() {
    let mut fixture = Fixture::new();
    let session = fixture.session("one", "/project-a");
    fixture.remember(session, "edit");
    fixture.remember(session, "edit");
    fixture.app.world_mut().despawn(session);
    fixture.resolve(session, Some("/repository-a"), Some("/project-a"));
    let next = fixture.session("one", "/project-b");
    fixture.resolve(next, Some("/repository-a"), Some("/project-b"));
    assert!(fixture.allows(next, "edit"));
    assert_eq!(fixture.count(), 1);
}

#[test]
fn unavailable_filesystem_scope_remains_transient_and_ends_with_its_session() {
    let mut fixture = Fixture::new();
    let session = fixture.session("one", "/missing");
    fixture.remember(session, "edit");
    fixture.resolve(session, None, None);
    let other = fixture.session("one", "/missing");
    fixture.resolve(other, None, None);
    assert!(fixture.allows(session, "edit"));
    assert!(!fixture.allows(other, "edit"));
    let file = fixture.file;
    let records = fixture
        .app
        .world_mut()
        .run_system_once(
            move |agents: Query<(&ChildOf, &AgentId), With<Agent>>,
                  scopes: Query<(&ChildOf, &Scope, &Name)>,
                  rules: Query<(&ChildOf, &Name), With<Grant>>| {
                let mut count = 0usize;
                for (parent, _) in &rules {
                    let Ok((parent, scope, _)) = scopes.get(parent.parent()) else {
                        continue;
                    };
                    if scope.session.is_some() {
                        continue;
                    }
                    if let Ok((parent, _)) = agents.get(parent.parent())
                        && parent.parent() == file
                    {
                        count += 1;
                    }
                }
                count
            },
        )
        .unwrap();
    assert_eq!(records, 0);
    fixture.app.world_mut().despawn(session);
    fixture.app.world_mut().flush();
    assert_eq!(fixture.count(), 0);
}

#[test]
fn changing_directory_invalidates_the_binding_before_the_next_update() {
    let mut fixture = Fixture::new();
    let session = fixture.session("one", "/project-a");
    fixture.remember(session, "edit");
    fixture.resolve(session, None, Some("/project-a"));
    assert!(fixture.allows(session, "edit"));
    fixture
        .app
        .world_mut()
        .entity_mut(session)
        .insert(Cwd("/project-b".into()));
    assert!(!fixture.allows(session, "edit"));
    fixture.app.update();
    fixture.resolve(session, None, Some("/project-b"));
    assert!(!fixture.allows(session, "edit"));
}
