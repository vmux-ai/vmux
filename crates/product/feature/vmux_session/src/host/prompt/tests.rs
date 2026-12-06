use super::*;
#[cfg(host)]
use bevy_cef::prelude::UiInput;
use bevy_ecs::system::RunSystemOnce;
use vmux_api::prompt_media::ChatAttachment;
#[cfg(host)]
use vmux_session::{AgentConversationTitle, QueuedPrompts, RunState, SessionId};

#[cfg(host)]
use crate::event::{ChatCancel, ChatCancelQueuedPrompt, ChatEscape, ChatStop, ChatSubmit};
#[cfg(host)]
use crate::host::composer::ComposerState;
#[cfg(host)]
use crate::host::session::{ChatAttachmentProjection, SessionView};

#[cfg(host)]
struct TestSession;

#[cfg(host)]
impl TestSession {
    fn bundle() -> impl Bundle {
        (
            vmux_session::Session,
            SessionId("session".into()),
            vmux_session::AgentId("mock".into()),
            vmux_ecs::Cwd("/tmp".into()),
            vmux_ecs::ProcessAnchor(vmux_ecs::ProcessId::new()),
        )
    }
}

struct Started(App);

impl Started {
    fn empty() -> Self {
        let mut app = App::new();
        app.add_plugins((crate::host::state::ChatUiStatePlugin, ChatPromptPlugin));
        app.update();
        Self(app)
    }

    fn attach(&mut self, paths: &[&str]) {
        let mut added = Vec::with_capacity(paths.len());
        for path in paths {
            added.push(ChatAttachment {
                path: path.to_string(),
                name: path.to_string(),
                mime_type: String::new(),
                size: 0,
                preview_data_url: String::new(),
                media_url: String::new(),
            });
        }
        self.0.world_mut().write_message(Attach(added));
        self.0.update();
    }

    fn submit(&mut self) {
        self.0.world_mut().write_message(Submitted);
        self.0.update();
    }

    fn remove(&mut self, path: &str) {
        self.0
            .world_mut()
            .write_message(RemoveAttachment(path.to_string()));
        self.0.update();
    }

    fn paths(&self) -> Vec<&str> {
        let mut paths = Vec::new();
        let attachments = self
            .0
            .world()
            .iter_entities()
            .find_map(|entity| entity.get::<Attachments>())
            .expect("chat attachments");
        for attachment in &attachments.0 {
            paths.push(attachment.path.as_str());
        }
        paths
    }

    fn focus_revision(&mut self) -> u64 {
        let mut revisions = self.0.world_mut().query::<&ChatPromptFocusRevision>();
        revisions.single(self.0.world()).unwrap().0
    }
}

#[test]
fn attaching_accumulates_without_repeating_a_path() {
    let mut started = Started::empty();
    started.attach(&["a.png"]);
    started.attach(&["b.png", "a.png"]);

    assert_eq!(started.paths(), ["a.png", "b.png"]);
}

#[test]
fn submitting_spends_the_pile() {
    let mut started = Started::empty();
    started.attach(&["a.png", "b.png"]);
    started.submit();

    assert!(started.paths().is_empty());
}

#[test]
fn removing_the_last_attachment_empties_the_pile() {
    let mut started = Started::empty();
    started.attach(&["a.png"]);
    started.remove("a.png");

    assert!(started.paths().is_empty());
}

#[test]
fn attachment_selection_changes_advance_focus_revision() {
    let mut started = Started::empty();
    started.attach(&["a.png"]);
    assert_eq!(started.focus_revision(), 1);

    started.attach(&["a.png"]);
    assert_eq!(started.focus_revision(), 1);

    started.remove("a.png");
    assert_eq!(started.focus_revision(), 2);

    started.remove("a.png");
    assert_eq!(started.focus_revision(), 2);
}

#[cfg(host)]
struct InputFixture {
    app: App,
    session: Entity,
    webview: Entity,
}

#[cfg(host)]
impl InputFixture {
    fn new(state: RunState) -> Self {
        let mut app = App::new();
        app.add_plugins(ChatPromptInputPlugin);
        let session = app
            .world_mut()
            .spawn((TestSession::bundle(), crate::PromptQueue::default(), state))
            .id();
        let stack = app
            .world_mut()
            .spawn(vmux_ecs::EntityTarget::<crate::Session>::new(session))
            .id();
        let webview = app.world_mut().spawn((ChildOf(stack), SessionView)).id();
        Self {
            app,
            session,
            webview,
        }
    }

    fn submit(&mut self, text: &str) {
        self.app.world_mut().trigger(UiInput {
            webview: self.webview,
            payload: ChatSubmit { text: text.into() },
        });
        self.app.world_mut().flush();
    }

    fn enqueue(&mut self, text: &str) {
        let session = self.session;
        let text = text.to_string();
        self.app
            .world_mut()
            .run_system_once(move |mut queues: QueuedPrompts| {
                queues.enqueue(session, text.clone(), Vec::new(), false);
            })
            .unwrap();
    }

    fn queued(&mut self) -> Vec<(u64, String)> {
        let world = self.app.world_mut();
        let mut items = world.query_filtered::<(
            &ChildOf,
            &crate::QueuedPromptId,
            &vmux_ecs::Order,
            &vmux_ecs::PendingPrompt,
        ), With<crate::QueuedPrompt>>();
        let mut ordered = Vec::new();
        for (parent, id, order, body) in items.iter(world) {
            if world
                .get::<ChildOf>(parent.parent())
                .is_some_and(|root| root.parent() == self.session)
            {
                ordered.push((order.0, id.0, body.0.clone()));
            }
        }
        ordered.sort_unstable_by_key(|(order, _, _)| *order);
        let mut rows = Vec::new();
        for (_, id, text) in ordered {
            rows.push((id, text));
        }
        rows
    }
}

#[cfg(host)]
#[test]
fn first_prompt_updates_conversation_title_immediately() {
    let mut fixture = InputFixture::new(RunState::Idle);
    let text = "  make me a new\nJapanese restaurant website  ";
    fixture.submit(text);
    assert_eq!(
        fixture
            .app
            .world()
            .get::<AgentConversationTitle>(fixture.session),
        Some(&AgentConversationTitle(
            "make me a new Japanese restaurant website".into()
        ))
    );
    assert_eq!(fixture.queued(), [(0, text.to_string())]);
}

#[cfg(host)]
#[test]
fn owned_conversation_rejects_submit_without_spending_the_draft_or_attachments() {
    let mut fixture = InputFixture::new(RunState::Errored);
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.session)
        .insert(crate::RunError(
            "thread already has an active writer".into(),
        ));
    fixture
        .app
        .world_mut()
        .get_mut::<ComposerState>(fixture.webview)
        .unwrap()
        .update("keep this draft");
    fixture
        .app
        .world_mut()
        .get_mut::<ChatAttachmentProjection>(fixture.webview)
        .unwrap()
        .selected
        .push(ChatAttachment {
            path: "/tmp/image.png".into(),
            ..Default::default()
        });
    fixture.submit("keep this draft");
    assert!(fixture.queued().is_empty());
    assert_eq!(
        fixture.app.world().get::<RunState>(fixture.session),
        Some(&RunState::Errored)
    );
    assert!(
        fixture
            .app
            .world()
            .get::<crate::RunError>(fixture.session)
            .is_some_and(crate::RunError::in_use)
    );
    assert!(
        fixture
            .app
            .world()
            .get::<AgentConversationTitle>(fixture.session)
            .is_none()
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<ComposerState>(fixture.webview)
            .unwrap()
            .draft(),
        "keep this draft"
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<ChatAttachmentProjection>(fixture.webview)
            .unwrap()
            .selected[0]
            .path,
        "/tmp/image.png"
    );
}

#[cfg(host)]
#[test]
fn submitting_after_error_rearms_prompt_dispatch() {
    let mut fixture = InputFixture::new(RunState::Errored);
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.session)
        .insert(crate::RunError("failed".into()));
    fixture.submit("retry");
    assert!(matches!(
        fixture.app.world().get::<RunState>(fixture.session),
        Some(RunState::Idle)
    ));
    assert_eq!(fixture.queued(), [(0, "retry".into())]);
    assert!(
        !fixture
            .app
            .world()
            .get::<crate::PromptQueue>(fixture.session)
            .unwrap()
            .paused
    );
}

#[cfg(host)]
#[test]
fn normal_cancel_overrides_pending_flush() {
    let mut fixture = InputFixture::new(RunState::Idle);
    fixture.enqueue("queued");
    let session = fixture.session;
    assert!(
        fixture
            .app
            .world_mut()
            .run_system_once(move |mut queues: QueuedPrompts| queues.request_flush(session))
            .unwrap()
    );
    fixture.app.world_mut().trigger(UiInput {
        webview: fixture.webview,
        payload: ChatCancel,
    });
    fixture.app.world_mut().flush();
    assert!(
        !fixture
            .app
            .world()
            .get::<crate::PromptQueue>(session)
            .unwrap()
            .flush_pending()
    );
    assert_eq!(fixture.queued(), [(0, "queued".into())]);
}

#[cfg(host)]
#[test]
fn stop_with_queued_work_flushes_and_rearms_the_session() {
    let mut fixture = InputFixture::new(RunState::Errored);
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.session)
        .insert(crate::RunError("failed".into()));
    fixture.enqueue("retry");
    fixture
        .app
        .world_mut()
        .get_mut::<crate::PromptQueue>(fixture.session)
        .unwrap()
        .paused = true;
    fixture.app.world_mut().trigger(UiInput {
        webview: fixture.webview,
        payload: ChatStop,
    });
    fixture.app.world_mut().flush();
    assert!(matches!(
        fixture.app.world().get::<RunState>(fixture.session),
        Some(RunState::Idle)
    ));
    let queue = fixture
        .app
        .world()
        .get::<crate::PromptQueue>(fixture.session)
        .unwrap();
    assert!(queue.flush_pending());
    assert!(!queue.paused);
    assert_eq!(fixture.queued(), [(0, "retry".into())]);
}

#[cfg(host)]
#[test]
fn idle_escape_clears_the_host_owned_composer_draft() {
    let mut fixture = InputFixture::new(RunState::Idle);
    fixture
        .app
        .world_mut()
        .get_mut::<ComposerState>(fixture.webview)
        .unwrap()
        .effect("draft", false);
    fixture.app.world_mut().trigger(UiInput {
        webview: fixture.webview,
        payload: ChatEscape,
    });
    fixture.app.world_mut().flush();
    assert_eq!(
        fixture
            .app
            .world()
            .get::<ComposerState>(fixture.webview)
            .unwrap()
            .draft(),
        ""
    );
}

#[cfg(host)]
#[test]
fn cancel_queued_prompt_removes_only_target() {
    let mut fixture = InputFixture::new(RunState::Idle);
    fixture.enqueue("first");
    fixture.enqueue("second");
    let rows = fixture.queued();
    fixture.app.world_mut().trigger(UiInput {
        webview: fixture.webview,
        payload: ChatCancelQueuedPrompt { id: rows[1].0 },
    });
    fixture.app.world_mut().flush();
    assert_eq!(fixture.queued(), [rows[0].clone()]);
}
