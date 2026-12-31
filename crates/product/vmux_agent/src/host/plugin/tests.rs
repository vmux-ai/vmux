use std::path::PathBuf;
use std::time::Duration;
use vmux_api::session::SessionRouteUrl;

use bevy_ecs::system::RunSystemOnce;
use bevy_time::Time;
use vmux_api::session::{PlanEntryUpdate, PlanItemPriority, PlanItemStatus, PlanSummary};
use vmux_contract::PendingPrompt;
use vmux_contract::layout::surface::{
    Browser, HostedPageBundle, LayoutCef, SurfaceBlocked, SurfaceHandoff, WarmPageSpare,
};
use vmux_contract::layout::window::{VmuxWindow, WindowHost};
use vmux_contract::session::state::{ChatUiState, SessionDetailUiState};
use vmux_contract::session::surface::{SetupTarget, SetupView};
use vmux_contract::session::{
    AgentConversationTitle, PromptQueue, QueuedPrompt, QueuedPrompts, RunState, SetupPending,
};
use vmux_contract::team::{Agent, Profile};
use vmux_ecs::page::{PageReady, PrewarmPage};
use vmux_ecs::{Cwd, PageOpenId, ProcessAnchor, UiIpcPlugin, UiStatePlugin};
use vmux_flex::Visibility;

use super::*;
use crate::AgentSettings;
use crate::host::acp::registry::{Distribution, RegistryAgent};
use crate::host::attach::AcpAgentAttachment;
use crate::host::navigation::{NavigationPlugin, SwapSet};

#[derive(Resource)]
struct DeferredPrompt(Entity);

fn queue_prompt(prompt: Res<DeferredPrompt>, mut queues: QueuedPrompts) {
    queues.enqueue(prompt.0, "first".into(), Vec::new(), false);
}

fn registry_agent(id: &str, name: &str, icon: Option<&str>) -> RegistryAgent {
    RegistryAgent {
        id: id.to_string(),
        name: name.to_string(),
        version: None,
        description: None,
        icon: icon.map(str::to_string),
        distribution: Distribution::default(),
    }
}

#[test]
fn acp_attach_gives_profile_agent_and_icon() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_session::QueuePlugin,
    ));
    app.add_systems(Update, attach);
    let session = app.world_mut().spawn(Session).id();
    let stack = app.world_mut().spawn_empty().id();
    app.world_mut().spawn(AcpAgentAttachment::from((
        (session, stack),
        "mistral-vibe".to_string(),
        "Task".to_string(),
        "Mistral Vibe".to_string(),
        "sid-1".to_string(),
        PathBuf::from("/tmp"),
        Some("https://cdn.example/vibe.svg".to_string()),
        None,
    )));
    app.update();

    let world = app.world();
    let profile = world.get::<Profile>(session).expect("profile");
    assert_eq!(profile.name, "Mistral Vibe");
    assert_eq!(
        profile.icon.as_deref(),
        Some("https://cdn.example/vibe.svg")
    );
    let agent = world.get::<Agent>(session).expect("agent");
    assert_eq!(agent.sid, "sid-1");
    let meta = world.get::<PageMetadata>(stack).expect("meta");
    assert_eq!(meta.title, "Task");
    assert_eq!(meta.icon.as_ref(), "https://cdn.example/vibe.svg");
    assert_eq!(
        Entity::from(*world.get::<EntityTarget<Session>>(stack).unwrap()),
        session
    );
}

#[test]
fn acp_attach_preserves_queued_prompts() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_session::QueuePlugin,
    ));
    app.add_systems(Update, attach);
    app.add_systems(Update, queue_prompt.before(attach));
    let session = app.world_mut().spawn(Session).id();
    app.insert_resource(DeferredPrompt(session));
    let stack = app.world_mut().spawn_empty().id();
    app.world_mut().spawn(AcpAgentAttachment::from((
        (session, stack),
        "codex".to_string(),
        "Task".to_string(),
        "Codex".to_string(),
        "sid-1".to_string(),
        PathBuf::from("/tmp"),
        None,
        None,
    )));

    app.update();

    let mut items = app
        .world_mut()
        .query_filtered::<&PendingPrompt, With<QueuedPrompt>>();
    assert_eq!(items.single(app.world()).unwrap().0, "first");
}

#[test]
fn resumed_attachment_keeps_the_prompt_derived_title() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_session::QueuePlugin,
    ));
    app.add_systems(Update, attach);
    let session = app.world_mut().spawn(Session).id();
    let stack = app.world_mut().spawn_empty().id();
    app.world_mut().spawn((
        AcpAgentAttachment::from((
            (session, stack),
            "codex".to_string(),
            "Stored title".to_string(),
            "Codex".to_string(),
            "sid-1".to_string(),
            PathBuf::from("/tmp"),
            None,
            Some("resume-1".into()),
        )),
        DeferredAttachmentPrompt {
            text: Some("Investigate the renderer race".into()),
            attachments: Vec::new(),
        },
    ));

    app.update();

    assert_eq!(
        app.world()
            .get::<AgentConversationTitle>(session)
            .map(|title| title.0.as_str()),
        Some("Investigate the renderer race")
    );
}

#[test]
fn page_open_finishes_only_after_attachment_succeeds() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_session::QueuePlugin,
    ));
    app.add_systems(Update, attach);
    let session = app.world_mut().spawn(Session).id();
    let stack = app.world_mut().spawn_empty().id();
    let task = app
        .world_mut()
        .spawn((
            PageOpenTask {
                id: PageOpenId::new(),
                stack,
                url: String::from(SessionRouteUrl(
                    &Route::Session(SessionId("sid-1".into())),
                    "vmux",
                )),
                request_id: None,
            },
            PageOpenDeferred,
        ))
        .id();
    app.world_mut().spawn((
        AcpAgentAttachment::from((
            (session, stack),
            "codex".to_string(),
            "Task".to_string(),
            "Codex".to_string(),
            "sid-1".to_string(),
            PathBuf::from("/tmp"),
            None,
            None,
        )),
        EntityTarget::<PageOpenTask>::new(task),
    ));

    app.update();

    assert!(app.world().get::<PageOpenDeferred>(task).is_none());
    assert!(app.world().get::<PageOpenHandled>(task).is_some());
}

#[test]
fn non_inline_attachment_retains_the_previous_surface_until_paint() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_session::QueuePlugin,
    ));
    app.add_systems(Update, attach);
    let session = app.world_mut().spawn(Session).id();
    let navigation = PageOpenId::new();
    let stack = app.world_mut().spawn(PageNavigation(navigation)).id();
    let previous = app.world_mut().spawn((Browser, ChildOf(stack))).id();
    app.world_mut().spawn((
        AcpAgentAttachment::from((
            (session, stack),
            "codex".to_string(),
            "Task".to_string(),
            "Codex".to_string(),
            "sid-1".to_string(),
            PathBuf::from("/tmp"),
            None,
            None,
        )),
        PageNavigation(navigation),
    ));

    app.update();

    assert!(app.world().get_entity(previous).is_ok());
    assert!(app.world().get::<SurfaceBlocked>(previous).is_some());
    let incoming = app
        .world()
        .get::<Children>(stack)
        .unwrap()
        .iter()
        .find(|child| *child != previous)
        .unwrap();
    assert!(app.world().get::<SurfaceHandoff>(incoming).is_some());
    let now = app.world().resource::<Time>().elapsed();
    assert!(
        app.world()
            .get::<SurfaceHandoff>(incoming)
            .is_some_and(|handoff| {
                now + Duration::from_secs(10)
                    >= handoff.started_at.saturating_add(SurfaceHandoff::TIMEOUT)
            })
    );
    assert_eq!(
        app.world().get::<Visibility>(incoming),
        Some(&Visibility::Hidden)
    );
}

#[test]
fn superseded_page_navigation_discards_pending_attachment() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_session::QueuePlugin,
    ));
    app.add_systems(Update, attach);
    let session = app.world_mut().spawn(Session).id();
    let current = PageOpenId::new();
    let stale = PageOpenId::new();
    let stack = app.world_mut().spawn(PageNavigation(current)).id();
    let operation = app
        .world_mut()
        .spawn((
            AcpAgentAttachment::from((
                (session, stack),
                "codex".to_string(),
                "Task".to_string(),
                "Codex".to_string(),
                "sid-1".to_string(),
                PathBuf::from("/tmp"),
                None,
                None,
            )),
            PageNavigation(stale),
        ))
        .id();

    app.update();

    assert!(app.world().get_entity(operation).is_err());
    assert!(app.world().get::<PageMetadata>(stack).is_none());
    assert!(app.world().get::<ProcessAnchor>(session).is_none());
}

#[test]
fn despawned_session_attachment_is_discarded_without_panicking() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_session::QueuePlugin,
    ));
    app.add_systems(Update, attach);
    let session = app.world_mut().spawn(Session).id();
    let stack = app.world_mut().spawn_empty().id();
    app.world_mut().entity_mut(session).despawn();
    let operation = app
        .world_mut()
        .spawn(AcpAgentAttachment::from((
            (session, stack),
            "codex".to_string(),
            "Task".to_string(),
            "Codex".to_string(),
            "sid-dead".to_string(),
            PathBuf::from("/tmp"),
            None,
            None,
        )))
        .id();

    app.update();

    assert!(app.world().get_entity(operation).is_err());
    assert!(app.world().get::<PageMetadata>(stack).is_none());
}

#[test]
fn acp_plan_updates_normalize_into_canonical_session_plan() {
    let mut app = App::new();
    app.add_plugins(vmux_session::DomainPlugin)
        .add_message::<AcpSessionPlanUpdated>()
        .add_systems(Update, ingest);
    let session = app
        .world_mut()
        .spawn((
            Session,
            SessionId("sess-acp-1".to_string()),
            AgentId("codex".to_string()),
            Name::new("ACP Plan"),
        ))
        .id();
    app.world_mut().write_message(AcpSessionPlanUpdated {
        sid: "sess-acp-1".to_string(),
        generation: 2,
        provider: "acp".to_string(),
        conversation_id: "sess-acp-1".to_string(),
        entries: vec![
            PlanEntryUpdate {
                content: "Inspect".to_string(),
                status: PlanItemStatus::Completed,
                priority: Some(PlanItemPriority::High),
                source_item_id: None,
            },
            PlanEntryUpdate {
                content: "Implement".to_string(),
                status: PlanItemStatus::InProgress,
                priority: Some(PlanItemPriority::Medium),
                source_item_id: None,
            },
        ],
    });
    app.update();
    app.update();

    let summary = app.world().get::<PlanSummary>(session).cloned().unwrap();
    assert_eq!(summary.revision, 1);
    assert_eq!(summary.completed, 1);
    assert_eq!(summary.total, 2);
    assert_eq!(summary.current_item.as_deref(), Some("Implement"));
}

struct SetupRouting {
    app: App,
    stack: Entity,
    spare: Entity,
}

impl SetupRouting {
    fn new(ready: bool) -> Self {
        let mut registration = App::new();
        registration.add_plugins(vmux_session::SessionPlugin);
        registration.world_mut().spawn(AgentSettings::default());
        registration
            .world_mut()
            .spawn(PrewarmPage::exact("vmux://start", "Start", 2));
        registration.world_mut().run_schedule(PreStartup);
        registration.world_mut().run_schedule(Startup);
        let pools: Vec<_> = registration
            .world_mut()
            .query::<&PrewarmPage>()
            .iter(registration.world())
            .cloned()
            .collect();
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            UiIpcPlugin,
            vmux_session::DomainPlugin,
            UiStatePlugin::<ChatUiState>::default(),
            UiStatePlugin::<SessionDetailUiState>::default(),
            NavigationPlugin,
        ))
        .add_systems(
            Update,
            attach
                .after(PageOpenSet::HandleKnownPages)
                .after(SwapSet)
                .before(PageOpenSet::Respond),
        )
        .add_message::<SwapStackSession>()
        .add_message::<PageOpenRequest>();
        app.world_mut().spawn(AgentSettings::default());
        let setup_url = pools
            .iter()
            .find(|pool| pool.url == String::from(SessionRouteUrl(&Route::Setup, "vmux")))
            .expect("setup prewarm pool")
            .url;
        for pool in pools {
            app.world_mut().spawn(pool);
        }
        let host = app.world_mut().spawn_empty().id();
        let shell = app.world_mut().spawn((VmuxWindow, WindowHost(host))).id();
        app.world_mut()
            .spawn((LayoutCef, PageReady {}, ChildOf(shell)));
        let stack = app.world_mut().spawn(ChildOf(shell)).id();
        let spare = app
            .world_mut()
            .spawn((
                HostedPageBundle::from((setup_url, "Sessions")),
                WarmPageSpare { url: setup_url },
                ChildOf(shell),
            ))
            .id();
        if ready {
            app.world_mut().entity_mut(spare).insert(PageReady {});
        }
        Self { app, stack, spare }
    }

    fn open(&mut self) -> Entity {
        let id = PageOpenId::new();
        self.app
            .world_mut()
            .entity_mut(self.stack)
            .insert(PageNavigation(id));
        let task = self
            .app
            .world_mut()
            .spawn(PageOpenTask {
                id,
                stack: self.stack,
                url: String::from(SessionRouteUrl(&Route::Setup, "vmux")),
                request_id: None,
            })
            .id();
        self.app.update();
        self.app.update();
        task
    }

    fn view(&mut self) -> Entity {
        self.app
            .world_mut()
            .query::<(Entity, &ChildOf, &PageMetadata)>()
            .iter(self.app.world())
            .find(|(_, parent, metadata)| {
                parent.parent() == self.stack
                    && metadata.url == String::from(SessionRouteUrl(&Route::Setup, "vmux"))
            })
            .unwrap()
            .0
    }
}

#[test]
fn selecting_an_agent_attaches_the_session_in_the_reused_setup_page() {
    let mut fixture = SetupRouting::new(true);
    fixture.open();
    let view = fixture.view();
    fixture.app.world_mut().entity_mut(view).insert(SetupView);
    fixture
        .app
        .world_mut()
        .spawn(registry_agent("mistral-vibe", "Mistral Vibe", None));
    let session = fixture
        .app
        .world_mut()
        .spawn((
            Session,
            SessionId("vibe-setup".into()),
            Name::new("New session"),
            Cwd(PathBuf::from("/tmp")),
            AgentId("mistral-vibe".into()),
            SetupPending,
            PromptQueue::default(),
        ))
        .id();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.stack)
        .insert((EntityTarget::<Session>::new(session), SetupTarget));
    let task = fixture.open();
    assert!(fixture.app.world().get::<PageOpenHandled>(task).is_some());
    assert!(fixture.app.world().get::<ProcessAnchor>(session).is_some());
    assert!(matches!(
        fixture.app.world().get::<RunState>(session),
        Some(RunState::Idle)
    ));
    assert_eq!(fixture.view(), view);
    assert!(fixture.app.world().get::<SessionView>(view).is_some());
    assert_eq!(
        fixture.app.world().get::<PageMetadata>(view).unwrap().url,
        "vmux://start/onboarding/agent"
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<PageMetadata>(view)
            .unwrap()
            .title
            .replace(['\u{2068}', '\u{2069}'], ""),
        "Setup Mistral Vibe"
    );
    assert!(
        fixture
            .app
            .world_mut()
            .run_system_once(move |queues: QueuedPrompts| queues.empty(session))
            .unwrap()
    );
}

#[test]
fn setup_opens_a_cold_page_when_its_prewarmed_renderer_is_not_ready() {
    let mut fixture = SetupRouting::new(false);
    let task = fixture.open();
    assert!(fixture.app.world().get::<PageOpenHandled>(task).is_some());
    assert_ne!(fixture.view(), fixture.spare);
}
