use super::*;
use vmux_ecs::OperationState;

struct Fixture {
    app: App,
    root: Entity,
    ticket: Ticket,
}

impl Fixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((vmux_test::TestCorePlugins, FoldPlugin));
        let root = app.world_mut().spawn(Root("/store/folds.ron".into())).id();
        app.update();
        let ticket = vmux_test::TestDriver(&mut app)
            .drain_messages::<LoadRequest>()
            .into_iter()
            .next()
            .unwrap()
            .0;
        app.world_mut().write_message(LoadCompleted {
            ticket: ticket.clone(),
            result: Ok(Snapshot::default()),
        });
        app.update();
        Self { app, root, ticket }
    }

    fn change(&mut self, lines: &[u32]) -> SaveRequest {
        let mut query = self
            .app
            .world_mut()
            .query_filtered::<(&FileId, &Collapsed, &ChildOf), With<Record>>();
        let expand = query
            .iter(self.app.world())
            .find_map(|(id, collapsed, parent)| {
                (parent.parent() == self.ticket.owner
                    && id.0 == std::path::Path::new("/files/shared.rs"))
                .then(|| collapsed.0.clone())
            })
            .unwrap_or_default();
        self.app.world_mut().write_message(UpdateRequest {
            ticket: self.ticket.clone(),
            file: FileId("/files/shared.rs".into()),
            mutation: Mutation {
                collapse: lines.iter().copied().collect(),
                expand,
            },
        });
        self.app.update();
        self.take_save()
    }

    fn take_save(&mut self) -> SaveRequest {
        self.app
            .world_mut()
            .resource_mut::<Messages<SaveRequest>>()
            .drain()
            .next()
            .unwrap()
    }

    fn finish(&mut self, request: &SaveRequest, result: Result<(), String>) {
        self.app.world_mut().write_message(SaveCompleted {
            ticket: request.ticket.clone(),
            operation: request.operation,
            revision: request.revision,
            result,
        });
        self.app.update();
    }
}

#[test]
fn failed_saves_retain_dirty_state_and_wait_for_explicit_retry() {
    let mut fixture = Fixture::new();
    let request = fixture.change(&[7, 2]);
    fixture.finish(&request, Err("disk full".into()));
    let state = fixture.app.world().get::<State>(fixture.root).unwrap();
    assert_eq!(state.dirty, Some(request.revision));
    assert_eq!(state.error.as_deref(), Some("disk full"));
    fixture.app.update();
    assert!(
        fixture
            .app
            .world_mut()
            .resource_mut::<Messages<SaveRequest>>()
            .drain()
            .next()
            .is_none()
    );
    fixture
        .app
        .world_mut()
        .write_message(RetryRequest(fixture.ticket.clone()));
    fixture.app.update();
    let retry = fixture.take_save();
    assert_eq!(retry.snapshot.files["/files/shared.rs"], [2, 7]);
    fixture.finish(&retry, Ok(()));
    let state = fixture.app.world().get::<State>(fixture.root).unwrap();
    assert!(state.dirty.is_none());
    assert!(state.error.is_none());
    assert_eq!(
        fixture.app.world().get::<OperationState>(retry.operation),
        Some(&OperationState::Succeeded)
    );
}

#[test]
fn older_save_success_cannot_clear_newer_fold_changes() {
    let mut fixture = Fixture::new();
    let first = fixture.change(&[2]);
    fixture.app.world_mut().write_message(UpdateRequest {
        ticket: fixture.ticket.clone(),
        file: FileId("/files/shared.rs".into()),
        mutation: Mutation {
            collapse: [9].into(),
            expand: [2].into(),
        },
    });
    fixture.app.update();
    fixture.finish(&first, Ok(()));
    let second = fixture.take_save();
    assert!(second.revision > first.revision);
    assert_eq!(second.snapshot.files["/files/shared.rs"], [9]);
    fixture.finish(&first, Ok(()));
    assert_eq!(
        fixture
            .app
            .world()
            .get::<State>(fixture.root)
            .unwrap()
            .saving,
        Some(second.revision)
    );
    fixture.finish(&second, Ok(()));
    assert_eq!(
        fixture
            .app
            .world()
            .get::<State>(fixture.root)
            .unwrap()
            .loaded,
        Some(second.revision)
    );
}

#[test]
fn same_frame_fold_deltas_keep_fifo_order_and_noop_updates_do_not_save() {
    let mut fixture = Fixture::new();
    for (collapse, expand) in [
        (&[2][..], &[][..]),
        (&[7][..], &[2][..]),
        (&[2][..], &[7][..]),
    ] {
        fixture.app.world_mut().write_message(UpdateRequest {
            ticket: fixture.ticket.clone(),
            file: FileId("/files/shared.rs".into()),
            mutation: Mutation {
                collapse: collapse.iter().copied().collect(),
                expand: expand.iter().copied().collect(),
            },
        });
    }
    fixture.app.update();
    let save = fixture.take_save();
    assert_eq!(save.snapshot.files["/files/shared.rs"], [2]);
    assert_eq!(save.snapshot.files.len(), 1);
    fixture.finish(&save, Ok(()));
    fixture.app.world_mut().write_message(UpdateRequest {
        ticket: fixture.ticket.clone(),
        file: FileId("/files/shared.rs".into()),
        mutation: Mutation {
            collapse: [2].into(),
            expand: [99].into(),
        },
    });
    fixture.app.update();
    assert!(
        fixture
            .app
            .world_mut()
            .resource_mut::<Messages<SaveRequest>>()
            .drain()
            .next()
            .is_none()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<State>(fixture.root)
            .unwrap()
            .dirty
            .is_none()
    );
}

#[test]
fn duplicate_file_identity_refuses_mutation_without_losing_existing_folds() {
    let mut fixture = Fixture::new();
    let save = fixture.change(&[2]);
    fixture.finish(&save, Ok(()));
    fixture.app.world_mut().spawn((
        Record,
        FileId("/files/shared.rs".into()),
        Collapsed([99].into()),
        ChildOf(fixture.root),
    ));
    fixture.app.world_mut().write_message(UpdateRequest {
        ticket: fixture.ticket.clone(),
        file: FileId("/files/shared.rs".into()),
        mutation: Mutation {
            collapse: [7].into(),
            expand: [2, 99].into(),
        },
    });
    fixture.app.update();
    let mut records = fixture.app.world_mut().query::<&Collapsed>();
    let mut lines: Vec<_> = records
        .iter(fixture.app.world())
        .map(|lines| lines.0.clone())
        .collect();
    lines.sort();
    assert_eq!(lines, [BTreeSet::from([2]), BTreeSet::from([99])]);
    assert!(
        fixture
            .app
            .world()
            .get::<State>(fixture.root)
            .unwrap()
            .dirty
            .is_none()
    );
    assert!(
        fixture
            .app
            .world_mut()
            .resource_mut::<Messages<SaveRequest>>()
            .drain()
            .next()
            .is_none()
    );
}

#[test]
fn roots_isolate_file_identity_and_view_deltas_compose() {
    let mut fixture = Fixture::new();
    let other = fixture
        .app
        .world_mut()
        .spawn(Root("/other/folds.ron".into()))
        .id();
    fixture.app.update();
    let ticket = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<LoadRequest>>()
        .drain()
        .next()
        .unwrap()
        .0;
    fixture.app.world_mut().write_message(LoadCompleted {
        ticket: ticket.clone(),
        result: Ok(Snapshot::default()),
    });
    fixture.app.update();
    for line in [2, 7] {
        fixture.app.world_mut().write_message(UpdateRequest {
            ticket: fixture.ticket.clone(),
            file: FileId("/files/shared.rs".into()),
            mutation: Mutation {
                collapse: [line].into(),
                expand: Default::default(),
            },
        });
    }
    fixture.app.world_mut().write_message(UpdateRequest {
        ticket: ticket.clone(),
        file: FileId("/files/shared.rs".into()),
        mutation: Mutation {
            collapse: [99].into(),
            expand: BTreeSet::new(),
        },
    });
    fixture.app.update();
    let mut query = fixture
        .app
        .world_mut()
        .query_filtered::<(&FileId, &Collapsed, &ChildOf), With<Record>>();
    let mut first = None;
    let mut second = None;
    for (id, collapsed, parent) in query.iter(fixture.app.world()) {
        if id.0 == std::path::Path::new("/files/shared.rs") {
            if parent.parent() == fixture.ticket.owner {
                first = Some(collapsed.0.clone());
            } else if parent.parent() == ticket.owner {
                second = Some(collapsed.0.clone());
            }
        }
    }
    assert_eq!(first.unwrap(), [2, 7].into());
    assert_eq!(second.unwrap(), [99].into());
    assert_ne!(other, fixture.root);
}

#[test]
fn owner_removal_cancels_the_operation_and_refuses_its_late_result() {
    let mut fixture = Fixture::new();
    let request = fixture.change(&[2]);
    fixture.app.world_mut().despawn(fixture.root);
    let replacement = fixture
        .app
        .world_mut()
        .spawn(Root(request.ticket.path.clone()))
        .id();
    fixture.app.update();
    assert_eq!(
        fixture.app.world().get::<OperationState>(request.operation),
        Some(&OperationState::Canceled)
    );
    fixture.finish(&request, Ok(()));
    assert_eq!(
        fixture
            .app
            .world()
            .get::<State>(replacement)
            .unwrap()
            .loaded,
        None
    );
    assert!(fixture.app.world().get::<Loaded>(replacement).is_none());
}

#[test]
fn replacing_a_root_invalidates_mutations_and_load_results_from_its_old_generation() {
    let mut fixture = Fixture::new();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.root)
        .insert(Root(fixture.ticket.path.clone()));
    fixture.app.world_mut().write_message(UpdateRequest {
        ticket: fixture.ticket.clone(),
        file: FileId("/files/shared.rs".into()),
        mutation: Mutation {
            collapse: [2].into(),
            expand: BTreeSet::new(),
        },
    });
    fixture.app.update();
    let next = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<LoadRequest>>()
        .drain()
        .next()
        .unwrap()
        .0;
    assert_ne!(next.generation, fixture.ticket.generation);
    fixture.app.world_mut().write_message(LoadCompleted {
        ticket: fixture.ticket.clone(),
        result: Ok(Snapshot {
            files: [("/files/shared.rs".into(), vec![2])].into(),
        }),
    });
    fixture.app.update();
    assert!(fixture.app.world().get::<Loaded>(fixture.root).is_none());
    fixture.app.world_mut().write_message(LoadCompleted {
        ticket: next,
        result: Ok(Snapshot::default()),
    });
    fixture.app.update();
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query_filtered::<Entity, With<Record>>()
            .iter(fixture.app.world())
            .count(),
        0
    );
}

#[test]
fn unreadable_store_stays_failed_and_cannot_be_overwritten_by_an_update() {
    let mut fixture = Fixture::new();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.root)
        .insert(Root("/bad/folds.ron".into()));
    fixture.app.update();
    let ticket = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<LoadRequest>>()
        .drain()
        .next()
        .unwrap()
        .0;
    fixture.app.world_mut().write_message(LoadCompleted {
        ticket: ticket.clone(),
        result: Err("invalid RON".into()),
    });
    fixture.app.world_mut().write_message(UpdateRequest {
        ticket: ticket.clone(),
        file: FileId("/files/shared.rs".into()),
        mutation: Mutation {
            collapse: [2].into(),
            expand: BTreeSet::new(),
        },
    });
    fixture.app.update();
    assert_eq!(
        fixture
            .app
            .world()
            .get::<State>(fixture.root)
            .unwrap()
            .phase,
        Phase::Failed
    );
    assert!(
        fixture
            .app
            .world_mut()
            .resource_mut::<Messages<SaveRequest>>()
            .drain()
            .next()
            .is_none()
    );
    fixture.app.world_mut().write_message(RetryRequest(ticket));
    fixture.app.update();
    assert!(
        fixture
            .app
            .world_mut()
            .resource_mut::<Messages<LoadRequest>>()
            .drain()
            .next()
            .is_some()
    );
}
