use std::collections::VecDeque;

use bevy_app::{App, PostUpdate};
use bevy_ecs::prelude::*;
use vmux_query::{
    ApplyOptimisticRequest, CacheTagInvalidated, CacheTagRegistry, CommitOptimisticRequest,
    ConnectivityState, EnqueueMutationRequest, FlushMutation, InvalidateTagRequest,
    OfflineMutationQueue, OfflineQueueOverflow, OfflineQueuePlugin, OptimisticCommitted,
    OptimisticMutationPlugin, OptimisticRolledBack, OptimisticState, RollbackOptimisticRequest,
    TagInvalidationPlugin,
};

#[derive(Resource)]
struct Recorded<M: Message + Clone>(Vec<M>);

impl<M: Message + Clone> Default for Recorded<M> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

fn collect<M: Message + Clone>(mut reader: MessageReader<M>, mut out: ResMut<Recorded<M>>) {
    for msg in reader.read() {
        out.0.push(msg.clone());
    }
}

#[test]
fn tag_invalidation_increments_monotonic_generations_across_tags_and_registries() {
    let mut app = App::new();
    app.add_plugins(TagInvalidationPlugin)
        .init_resource::<Recorded<CacheTagInvalidated>>()
        .add_systems(PostUpdate, collect::<CacheTagInvalidated>);

    let reg_a = app.world_mut().spawn(CacheTagRegistry::default()).id();
    let reg_b = app.world_mut().spawn(CacheTagRegistry::default()).id();
    let unrelated = app.world_mut().spawn_empty().id();

    app.world_mut().write_message(InvalidateTagRequest {
        registry: reg_a,
        tag: "posts".to_string(),
    });
    app.world_mut().write_message(InvalidateTagRequest {
        registry: reg_a,
        tag: "users".to_string(),
    });
    app.world_mut().write_message(InvalidateTagRequest {
        registry: reg_a,
        tag: "posts".to_string(),
    });
    app.world_mut().write_message(InvalidateTagRequest {
        registry: reg_b,
        tag: "posts".to_string(),
    });
    app.world_mut().write_message(InvalidateTagRequest {
        registry: unrelated,
        tag: "posts".to_string(),
    });

    app.update();

    app.world_mut().write_message(InvalidateTagRequest {
        registry: reg_a,
        tag: "posts".to_string(),
    });

    app.update();

    let events = &app.world().resource::<Recorded<CacheTagInvalidated>>().0;
    assert_eq!(
        events,
        &vec![
            CacheTagInvalidated {
                registry: reg_a,
                tag: "posts".to_string(),
                generation: 1,
            },
            CacheTagInvalidated {
                registry: reg_a,
                tag: "users".to_string(),
                generation: 1,
            },
            CacheTagInvalidated {
                registry: reg_a,
                tag: "posts".to_string(),
                generation: 2,
            },
            CacheTagInvalidated {
                registry: reg_b,
                tag: "posts".to_string(),
                generation: 1,
            },
            CacheTagInvalidated {
                registry: reg_a,
                tag: "posts".to_string(),
                generation: 3,
            },
        ]
    );

    let state_a = app
        .world()
        .get::<CacheTagRegistry>(reg_a)
        .expect("reg_a must keep CacheTagRegistry");
    assert_eq!(state_a.generations.get("posts"), Some(&3));
    assert_eq!(state_a.generations.get("users"), Some(&1));

    let state_b = app
        .world()
        .get::<CacheTagRegistry>(reg_b)
        .expect("reg_b must keep CacheTagRegistry");
    assert_eq!(state_b.generations.get("posts"), Some(&1));
    assert_eq!(state_b.generations.get("users"), None);
}

#[test]
fn optimistic_apply_commit_rollback_and_stale_id_rejection() {
    let mut app = App::new();
    app.add_plugins((
        OptimisticMutationPlugin::<String>::default(),
        OptimisticMutationPlugin::<u32>::default(),
    ))
    .init_resource::<Recorded<OptimisticCommitted>>()
    .init_resource::<Recorded<OptimisticRolledBack>>()
    .add_systems(
        PostUpdate,
        (
            collect::<OptimisticCommitted>,
            collect::<OptimisticRolledBack>,
        ),
    );

    let title_entity = app
        .world_mut()
        .spawn(OptimisticState::from("v1".to_string()))
        .id();
    let count_entity = app.world_mut().spawn(OptimisticState::from(10_u32)).id();

    app.world_mut().write_message(ApplyOptimisticRequest {
        target: title_entity,
        mutation_id: 1,
        value: "v2".to_string(),
    });
    app.update();

    let state = app
        .world()
        .get::<OptimisticState<String>>(title_entity)
        .expect("title_entity missing state");
    assert_eq!(state.confirmed, "v1");
    assert_eq!(state.pending.as_deref(), Some("v2"));
    assert_eq!(state.pending_id, Some(1));

    app.world_mut().write_message(CommitOptimisticRequest {
        target: title_entity,
        mutation_id: 1,
    });
    app.update();

    let state = app
        .world()
        .get::<OptimisticState<String>>(title_entity)
        .expect("title_entity missing state");
    assert_eq!(state.confirmed, "v2");
    assert_eq!(state.pending, None);
    assert_eq!(state.pending_id, None);
    assert_eq!(
        app.world().resource::<Recorded<OptimisticCommitted>>().0,
        vec![OptimisticCommitted {
            target: title_entity,
            mutation_id: 1,
        }]
    );

    app.world_mut().write_message(ApplyOptimisticRequest {
        target: title_entity,
        mutation_id: 2,
        value: "v3-tentative".to_string(),
    });
    app.update();

    app.world_mut().write_message(RollbackOptimisticRequest {
        target: title_entity,
        mutation_id: 2,
    });
    app.update();

    let state = app
        .world()
        .get::<OptimisticState<String>>(title_entity)
        .expect("title_entity missing state");
    assert_eq!(state.confirmed, "v2");
    assert_eq!(state.pending, None);
    assert_eq!(state.pending_id, None);
    assert_eq!(
        app.world().resource::<Recorded<OptimisticRolledBack>>().0,
        vec![OptimisticRolledBack {
            target: title_entity,
            mutation_id: 2,
        }]
    );

    app.world_mut().write_message(ApplyOptimisticRequest {
        target: count_entity,
        mutation_id: 10,
        value: 11_u32,
    });
    app.update();

    app.world_mut().write_message(ApplyOptimisticRequest {
        target: count_entity,
        mutation_id: 11,
        value: 12_u32,
    });
    app.update();

    app.world_mut().write_message(CommitOptimisticRequest {
        target: count_entity,
        mutation_id: 10,
    });
    app.world_mut().write_message(RollbackOptimisticRequest {
        target: count_entity,
        mutation_id: 10,
    });
    app.update();

    let count_state = app
        .world()
        .get::<OptimisticState<u32>>(count_entity)
        .expect("count_entity missing state");
    assert_eq!(count_state.confirmed, 10);
    assert_eq!(count_state.pending, Some(12));
    assert_eq!(count_state.pending_id, Some(11));
    assert_eq!(
        app.world()
            .resource::<Recorded<OptimisticCommitted>>()
            .0
            .len(),
        1
    );
    assert_eq!(
        app.world()
            .resource::<Recorded<OptimisticRolledBack>>()
            .0
            .len(),
        1
    );

    app.world_mut().write_message(CommitOptimisticRequest {
        target: count_entity,
        mutation_id: 11,
    });
    app.update();

    app.world_mut().write_message(CommitOptimisticRequest {
        target: count_entity,
        mutation_id: 11,
    });
    app.world_mut().write_message(RollbackOptimisticRequest {
        target: count_entity,
        mutation_id: 11,
    });
    app.update();

    let count_state = app
        .world()
        .get::<OptimisticState<u32>>(count_entity)
        .expect("count_entity missing state");
    assert_eq!(count_state.confirmed, 12);
    assert_eq!(count_state.pending, None);
    assert_eq!(count_state.pending_id, None);
    assert_eq!(
        app.world().resource::<Recorded<OptimisticCommitted>>().0,
        vec![
            OptimisticCommitted {
                target: title_entity,
                mutation_id: 1,
            },
            OptimisticCommitted {
                target: count_entity,
                mutation_id: 11,
            },
        ]
    );
    assert_eq!(
        app.world().resource::<Recorded<OptimisticRolledBack>>().0,
        vec![OptimisticRolledBack {
            target: title_entity,
            mutation_id: 2,
        }]
    );
}

#[test]
fn offline_queue_buffers_bounds_overflow_flushes_fifo_and_passes_through_online() {
    let mut app = App::new();
    app.add_plugins(OfflineQueuePlugin::<String>::default())
        .init_resource::<Recorded<FlushMutation<String>>>()
        .init_resource::<Recorded<OfflineQueueOverflow>>()
        .add_systems(
            PostUpdate,
            (
                collect::<FlushMutation<String>>,
                collect::<OfflineQueueOverflow>,
            ),
        );

    let target = app
        .world_mut()
        .spawn((
            ConnectivityState::Offline,
            OfflineMutationQueue::<String> {
                pending: VecDeque::new(),
                max_len: 2,
            },
        ))
        .id();
    let zero_cap = app
        .world_mut()
        .spawn((
            ConnectivityState::Offline,
            OfflineMutationQueue::<String>::from(0),
        ))
        .id();

    for payload in ["m1", "m2", "m3", "m4"] {
        app.world_mut().write_message(EnqueueMutationRequest {
            target,
            payload: payload.to_string(),
        });
    }
    app.world_mut().write_message(EnqueueMutationRequest {
        target: zero_cap,
        payload: "drop-me".to_string(),
    });
    app.update();

    assert!(
        app.world()
            .resource::<Recorded<FlushMutation<String>>>()
            .0
            .is_empty()
    );
    let queue = app
        .world()
        .get::<OfflineMutationQueue<String>>(target)
        .expect("target missing queue");
    assert_eq!(
        queue.pending,
        VecDeque::from(["m1".to_string(), "m2".to_string()])
    );
    let zero_queue = app
        .world()
        .get::<OfflineMutationQueue<String>>(zero_cap)
        .expect("zero_cap missing queue");
    assert!(zero_queue.pending.is_empty());

    let overflows = &app.world().resource::<Recorded<OfflineQueueOverflow>>().0;
    assert_eq!(overflows.len(), 2);
    assert!(overflows.contains(&OfflineQueueOverflow {
        target,
        dropped_count: 2,
    }));
    assert!(overflows.contains(&OfflineQueueOverflow {
        target: zero_cap,
        dropped_count: 1,
    }));

    app.world_mut()
        .entity_mut(target)
        .insert(ConnectivityState::Online);
    app.world_mut().write_message(EnqueueMutationRequest {
        target,
        payload: "m5".to_string(),
    });
    app.update();

    assert_eq!(
        app.world().resource::<Recorded<FlushMutation<String>>>().0,
        vec![
            FlushMutation {
                target,
                payload: "m1".to_string(),
            },
            FlushMutation {
                target,
                payload: "m2".to_string(),
            },
            FlushMutation {
                target,
                payload: "m5".to_string(),
            },
        ]
    );
    let queue = app
        .world()
        .get::<OfflineMutationQueue<String>>(target)
        .expect("target missing queue");
    assert!(queue.pending.is_empty());

    app.world_mut().write_message(EnqueueMutationRequest {
        target,
        payload: "m6".to_string(),
    });
    app.world_mut().write_message(EnqueueMutationRequest {
        target,
        payload: "m7".to_string(),
    });
    app.update();

    assert_eq!(
        app.world().resource::<Recorded<FlushMutation<String>>>().0,
        vec![
            FlushMutation {
                target,
                payload: "m1".to_string(),
            },
            FlushMutation {
                target,
                payload: "m2".to_string(),
            },
            FlushMutation {
                target,
                payload: "m5".to_string(),
            },
            FlushMutation {
                target,
                payload: "m6".to_string(),
            },
            FlushMutation {
                target,
                payload: "m7".to_string(),
            },
        ]
    );
    let queue = app
        .world()
        .get::<OfflineMutationQueue<String>>(target)
        .expect("target missing queue");
    assert!(queue.pending.is_empty());
    assert_eq!(
        app.world()
            .resource::<Recorded<OfflineQueueOverflow>>()
            .0
            .len(),
        2
    );
}
