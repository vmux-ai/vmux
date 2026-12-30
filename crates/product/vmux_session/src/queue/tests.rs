use super::*;
use bevy_ecs::system::RunSystemOnce;
use vmux_api::protocol::AgentAttachment;

use super::{EnqueuePrompt as Enqueue, QueueRoot as Root};

struct QueueFixture {
    app: App,
    session: Entity,
}

impl QueueFixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins(QueuePlugin);
        let session = app
            .world_mut()
            .spawn((Session, PromptQueue::default()))
            .id();
        Self { app, session }
    }

    fn enqueue(&mut self, text: &str, attachments: Vec<AgentAttachment>, echoed: bool) {
        self.app.world_mut().trigger(Enqueue {
            session: self.session,
            text: text.into(),
            attachments,
            echoed,
        });
        self.app.world_mut().flush();
    }

    fn take(&mut self) -> Option<(u64, String, Vec<AgentAttachment>)> {
        let session = self.session;
        self.app
            .world_mut()
            .run_system_once(move |mut queues: QueuedPrompts| queues.take_next(session))
            .unwrap()
    }

    fn flush(&mut self) -> bool {
        let session = self.session;
        self.app
            .world_mut()
            .run_system_once(move |mut queues: QueuedPrompts| queues.request_flush(session))
            .unwrap()
    }

    fn visible(&mut self) -> Vec<(u64, String)> {
        let session = self.session;
        self.app
            .world_mut()
            .run_system_once(move |rows: QueuedPromptReads| {
                let mut result = Vec::new();
                for (id, text, _) in rows.visible(session) {
                    result.push((id, text.to_string()));
                }
                result
            })
            .unwrap()
    }
}

#[test]
fn canonical_items_dispatch_once_in_fifo_order() {
    let mut fixture = QueueFixture::new();
    fixture.enqueue("first", Vec::new(), false);
    fixture.enqueue("second", Vec::new(), false);
    assert_eq!(fixture.take().unwrap().1, "first");
    assert_eq!(fixture.take().unwrap().1, "second");
    assert!(fixture.take().is_none());
    assert!(fixture.visible().is_empty());
}

#[test]
fn pending_flush_includes_new_items_and_preserves_attachment_order() {
    let mut fixture = QueueFixture::new();
    let first = AgentAttachment {
        path: "/tmp/first.png".into(),
        name: "first".into(),
        mime_type: "image/png".into(),
        size: 1,
    };
    let second = AgentAttachment {
        path: "/tmp/second.png".into(),
        name: "second".into(),
        mime_type: "image/png".into(),
        size: 2,
    };
    fixture.enqueue("first", vec![first.clone()], false);
    assert!(fixture.flush());
    fixture.enqueue("second", vec![second.clone()], false);
    let (_, text, attachments) = fixture.take().unwrap();
    assert_eq!(text, "first\n\nsecond");
    assert_eq!(attachments, [first, second]);
    assert!(fixture.take().is_none());
}

#[test]
fn initial_echo_is_hidden_only_from_the_queue_projection() {
    let mut fixture = QueueFixture::new();
    fixture.enqueue("initial", Vec::new(), true);
    assert!(fixture.visible().is_empty());
    assert_eq!(fixture.take().unwrap().1, "initial");
    assert!(fixture.take().is_none());
}

#[test]
fn removing_queue_state_removes_only_its_prompt_children() {
    let mut fixture = QueueFixture::new();
    fixture.enqueue("pending", Vec::new(), false);
    let unrelated = fixture.app.world_mut().spawn(ChildOf(fixture.session)).id();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.session)
        .remove::<PromptQueue>();
    fixture.app.world_mut().flush();
    assert!(fixture.visible().is_empty());
    assert!(fixture.app.world().get_entity(unrelated).is_ok());
    assert!(fixture.take().is_none());
}

#[test]
fn stable_id_removal_is_scoped_to_its_session() {
    let mut fixture = QueueFixture::new();
    fixture.enqueue("keep", Vec::new(), false);
    fixture.enqueue("remove", Vec::new(), false);
    let rows = fixture.visible();
    let removed_id = rows[1].0;
    let other = fixture
        .app
        .world_mut()
        .spawn((Session, PromptQueue::default()))
        .id();
    fixture.app.world_mut().trigger(Enqueue {
        session: other,
        text: "other".into(),
        attachments: Vec::new(),
        echoed: false,
    });
    fixture.app.world_mut().flush();
    let session = fixture.session;
    assert!(
        fixture
            .app
            .world_mut()
            .run_system_once(move |mut queues: QueuedPrompts| queues.remove(session, removed_id))
            .unwrap()
    );
    assert_eq!(fixture.visible(), vec![rows[0].clone()]);
    let other_text = fixture
        .app
        .world_mut()
        .run_system_once(move |mut queues: QueuedPrompts| queues.take_next(other))
        .unwrap()
        .unwrap()
        .1;
    assert_eq!(other_text, "other");
}

#[test]
fn same_update_enqueue_initializes_once_and_retains_both_items() {
    let mut fixture = QueueFixture::new();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.session)
        .remove::<PromptQueue>();
    let session = fixture.session;
    fixture
        .app
        .world_mut()
        .run_system_once(move |mut queues: QueuedPrompts| {
            queues.enqueue(session, "first".into(), Vec::new(), false);
            queues.enqueue(session, "second".into(), Vec::new(), false);
        })
        .unwrap();
    assert_eq!(
        fixture.visible(),
        [(0, "first".into()), (1, "second".into())]
    );
    assert_eq!(fixture.take().unwrap().1, "first");
    assert_eq!(fixture.take().unwrap().1, "second");
}

#[test]
fn same_update_cancel_and_dispatch_never_returns_the_canceled_item() {
    let mut fixture = QueueFixture::new();
    fixture.enqueue("cancel", Vec::new(), false);
    fixture.enqueue("send", Vec::new(), false);
    let canceled = fixture.visible()[0].0;
    let session = fixture.session;
    let dispatched = fixture
        .app
        .world_mut()
        .run_system_once(move |mut queues: QueuedPrompts| {
            assert!(queues.remove(session, canceled));
            let dispatched = queues.take_next(session).unwrap();
            assert!(queues.take_next(session).is_none());
            dispatched.1
        })
        .unwrap();
    assert_eq!(dispatched, "send");
    assert!(fixture.visible().is_empty());
}

#[test]
fn pause_and_flush_cancellation_preserve_ordinary_fifo_dispatch() {
    let mut fixture = QueueFixture::new();
    fixture.enqueue("first", Vec::new(), false);
    fixture.enqueue("second", Vec::new(), false);
    fixture
        .app
        .world_mut()
        .get_mut::<PromptQueue>(fixture.session)
        .unwrap()
        .paused = true;
    assert!(fixture.take().is_none());
    assert!(fixture.flush());
    let session = fixture.session;
    fixture
        .app
        .world_mut()
        .run_system_once(move |mut queues: QueuedPrompts| queues.cancel_flush(session))
        .unwrap();
    assert_eq!(fixture.take().unwrap().1, "first");
    assert_eq!(fixture.take().unwrap().1, "second");
    assert!(fixture.take().is_none());
}

#[test]
fn clearing_does_not_reuse_a_stale_cancel_id_and_order_compaction_preserves_fifo() {
    let mut fixture = QueueFixture::new();
    fixture.enqueue("old", Vec::new(), false);
    let old = fixture.visible()[0].0;
    let session = fixture.session;
    fixture
        .app
        .world_mut()
        .run_system_once(move |mut queues: QueuedPrompts| queues.clear(session))
        .unwrap();
    fixture.enqueue("first", Vec::new(), false);
    fixture
        .app
        .world_mut()
        .get_mut::<PromptQueue>(session)
        .unwrap()
        .next_order = u32::MAX;
    fixture.enqueue("second", Vec::new(), false);
    assert!(
        !fixture
            .app
            .world_mut()
            .run_system_once(move |mut queues: QueuedPrompts| queues.remove(session, old))
            .unwrap()
    );
    assert_eq!(fixture.take().unwrap().1, "first");
    assert_eq!(fixture.take().unwrap().1, "second");
}

#[test]
fn a_foreign_queue_root_cannot_be_read_canceled_cleared_or_dispatched() {
    let mut fixture = QueueFixture::new();
    fixture.enqueue("private", Vec::new(), false);
    let id = fixture.visible()[0].0;
    let root = fixture
        .app
        .world()
        .get::<PromptQueue>(fixture.session)
        .unwrap()
        .root;
    let other = fixture
        .app
        .world_mut()
        .spawn((
            Session,
            PromptQueue {
                root,
                ..Default::default()
            },
        ))
        .id();
    let visible = fixture
        .app
        .world_mut()
        .run_system_once(move |rows: QueuedPromptReads| rows.visible(other).len())
        .unwrap();
    assert_eq!(visible, 0);
    fixture
        .app
        .world_mut()
        .run_system_once(move |mut queues: QueuedPrompts| {
            assert!(!queues.remove(other, id));
            queues.clear(other);
            assert!(queues.take_next(other).is_none());
        })
        .unwrap();
    assert_eq!(fixture.take().unwrap().1, "private");
}

#[test]
fn initial_multi_enqueue_in_one_turn_preserves_all_prompts_under_one_root() {
    let mut fixture = QueueFixture::new();
    let session = fixture.session;
    fixture
        .app
        .world_mut()
        .run_system_once(move |mut queues: QueuedPrompts| {
            queues.enqueue(session, "first".to_string(), Vec::new(), false);
            queues.enqueue(session, "second".to_string(), Vec::new(), false);
        })
        .unwrap();
    fixture.app.update();

    assert_eq!(
        fixture
            .app
            .world_mut()
            .query_filtered::<Entity, With<Root>>()
            .iter(fixture.app.world())
            .count(),
        1
    );
    assert_eq!(fixture.take().unwrap().1, "first");
    assert_eq!(fixture.take().unwrap().1, "second");
}

#[test]
fn despawning_session_with_queued_prompt_does_not_panic_on_child_root() {
    let mut fixture = QueueFixture::new();
    fixture.enqueue("queued before despawn", Vec::new(), false);
    fixture.app.world_mut().despawn(fixture.session);
    fixture.app.world_mut().flush();

    assert_eq!(
        fixture
            .app
            .world_mut()
            .query_filtered::<Entity, With<Root>>()
            .iter(fixture.app.world())
            .count(),
        0
    );
}
