use super::*;
use vmux_api::open_target::PaneDirection;
use vmux_api::protocol::AgentRequestId;
use vmux_contract::AgentPaneDirection;
use vmux_contract::agent::{AgentReply, CommandOrigin};

struct OpenBesideFixture {
    app: App,
    anchor: ProcessId,
}

impl OpenBesideFixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_message::<AgentRequestMessage<AgentOpenBeside>>()
            .add_message::<AgentRequestBlocked>()
            .add_message::<crate::OpenBesideRequest>()
            .add_message::<AgentCommandResponse>()
            .add_systems(Update, open_beside);
        let pane = app.world_mut().spawn_empty().id();
        let stack = app.world_mut().spawn(ChildOf(pane)).id();
        let anchor = ProcessId::default();
        app.world_mut().spawn((anchor, ChildOf(stack)));
        Self { app, anchor }
    }

    fn request(&mut self) -> AgentRequestId {
        let request_id = AgentRequestId::default();
        self.app.world_mut().write_message(AgentRequestMessage {
            reply: AgentReply { request_id },
            origin: CommandOrigin::Agent {
                sid: None,
                anchor: Some(self.anchor),
            },
            payload: AgentOpenBeside {
                anchor: Some(self.anchor),
                target: None,
                direction: Some(AgentPaneDirection::Left),
                url: "https://example.com".to_string(),
                focus: true,
            },
        });
        request_id
    }
}

#[test]
fn open_beside_routes_from_the_layout_feature() {
    let mut fixture = OpenBesideFixture::new();
    let _request_id = fixture.request();
    fixture.app.update();

    let requests = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<crate::OpenBesideRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].request_id, None);
    assert_eq!(requests[0].direction, Some(PaneDirection::Left));
    assert!(!requests[0].focus);
}

#[test]
fn prerequisite_failure_blocks_layout_agent_requests() {
    let mut fixture = OpenBesideFixture::new();
    let request_id = fixture.request();
    fixture.app.world_mut().write_message(AgentRequestBlocked {
        anchor: fixture.anchor,
        reason: "worktree failed".to_string(),
    });
    fixture.app.update();

    assert!(
        fixture
            .app
            .world_mut()
            .resource_mut::<Messages<crate::OpenBesideRequest>>()
            .drain()
            .next()
            .is_none()
    );
    let responses = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<AgentCommandResponse>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(responses.len(), 1);
    assert_eq!(responses[0].request_id, request_id);
    assert_eq!(
        responses[0].result,
        AgentCommandResult::Error("worktree failed".to_string())
    );
}

#[test]
fn focus_pane_ignores_invalid_entity_bits_and_non_pane_targets() {
    #[derive(Resource, Default)]
    struct Activated(Vec<Entity>);

    let mut app = App::new();
    app.init_resource::<Activated>()
        .add_message::<FocusPaneRequest>()
        .add_systems(Update, focus_pane)
        .add_observer(
            |trigger: On<vmux_ecs::ActivateRequest>, mut activated: ResMut<Activated>| {
                activated.0.push(trigger.event().entity);
            },
        );
    let valid_pane = app.world_mut().spawn(crate::pane::Pane).id();
    let non_pane = app.world_mut().spawn_empty().id();

    for pane in [
        "pane:4294967295".to_string(),
        "pane:18446744073709551615".to_string(),
        crate::protocol::NodeId(crate::protocol::NodeKind::Tab, valid_pane.to_bits()).to_string(),
        crate::protocol::NodeId(crate::protocol::NodeKind::Pane, non_pane.to_bits()).to_string(),
        crate::protocol::NodeId(crate::protocol::NodeKind::Pane, valid_pane.to_bits()).to_string(),
    ] {
        app.world_mut().write_message(FocusPaneRequest { pane });
    }
    app.update();

    assert_eq!(app.world().resource::<Activated>().0, vec![valid_pane]);
}

#[test]
fn select_tab_routes_valid_indices_and_rejects_out_of_range() {
    let mut app = App::new();
    app.add_message::<AgentRequestMessage<AgentSelectTab>>()
        .add_message::<crate::tab::FocusRequest>()
        .add_message::<AgentCommandResponse>()
        .add_systems(Update, select_tab);
    let ok_id = AgentRequestId::default();
    let bad_id = AgentRequestId::default();
    for (request_id, index) in [(ok_id, 2), (bad_id, 0)] {
        app.world_mut().write_message(AgentRequestMessage {
            reply: AgentReply { request_id },
            origin: CommandOrigin::Agent {
                sid: None,
                anchor: None,
            },
            payload: AgentSelectTab {
                index: Some(index),
                target: None,
            },
        });
    }
    app.update();

    let requests: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<crate::tab::FocusRequest>>()
        .drain()
        .collect();
    assert_eq!(requests, vec![crate::tab::FocusRequest::index(1)]);
    let responses: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<AgentCommandResponse>>()
        .drain()
        .collect();
    assert_eq!(responses.len(), 2);
    assert_eq!(responses[0].result, AgentCommandResult::Ok);
    assert!(matches!(responses[1].result, AgentCommandResult::Error(_)));
}

#[test]
fn select_tab_and_open_beside_resolve_targets_in_host_ecs() {
    let mut app = App::new();
    app.add_message::<AgentRequestMessage<AgentSelectTab>>()
        .add_message::<AgentRequestMessage<AgentOpenBeside>>()
        .add_message::<AgentRequestBlocked>()
        .add_message::<crate::tab::FocusRequest>()
        .add_message::<crate::OpenBesideRequest>()
        .add_message::<AgentCommandResponse>()
        .add_systems(Update, (select_tab, open_beside));
    let active_space = app
        .world_mut()
        .spawn((
            crate::space::Space,
            crate::space::SpaceId("work".into()),
            Name::new("Work"),
            vmux_ecs::Active,
        ))
        .id();
    let inactive_space = app
        .world_mut()
        .spawn((
            crate::space::Space,
            crate::space::SpaceId("play".into()),
            Name::new("Play"),
        ))
        .id();
    let tab1 = app
        .world_mut()
        .spawn((
            crate::tab::Tab {
                name: "shell".into(),
                startup_dir: None,
            },
            vmux_ecs::Active,
            ChildOf(active_space),
        ))
        .id();
    let tab2 = app
        .world_mut()
        .spawn((
            crate::tab::Tab {
                name: "logs".into(),
                startup_dir: None,
            },
            ChildOf(active_space),
        ))
        .id();
    let pane1 = app
        .world_mut()
        .spawn((crate::pane::Pane, ChildOf(tab1)))
        .id();
    let pane2 = app
        .world_mut()
        .spawn((crate::pane::Pane, ChildOf(tab2)))
        .id();
    let play_tab = app
        .world_mut()
        .spawn((
            crate::tab::Tab {
                name: "other".into(),
                startup_dir: None,
            },
            ChildOf(inactive_space),
        ))
        .id();
    app.world_mut()
        .spawn((crate::pane::Pane, ChildOf(play_tab)));
    app.world_mut()
        .spawn(crate::active_pane::LocalActiveStackBundle::from(
            crate::active_pane::ActiveStack {
                tab: Some(tab1),
                pane: Some(pane1),
                stack: None,
            },
        ));

    let ok_select_id = AgentRequestId::default();
    let inactive_select_id = AgentRequestId::default();
    let open_id = AgentRequestId::default();

    app.world_mut().write_message(AgentRequestMessage {
        reply: AgentReply {
            request_id: ok_select_id,
        },
        origin: CommandOrigin::User,
        payload: AgentSelectTab {
            index: None,
            target: Some("Work:logs".into()),
        },
    });
    app.world_mut().write_message(AgentRequestMessage {
        reply: AgentReply {
            request_id: inactive_select_id,
        },
        origin: CommandOrigin::User,
        payload: AgentSelectTab {
            index: None,
            target: Some("Play:other".into()),
        },
    });
    app.world_mut().write_message(AgentRequestMessage {
        reply: AgentReply {
            request_id: open_id,
        },
        origin: CommandOrigin::User,
        payload: AgentOpenBeside {
            anchor: None,
            target: Some("Work:logs".into()),
            direction: Some(AgentPaneDirection::Right),
            url: "https://example.com".into(),
            focus: true,
        },
    });
    app.update();

    let focus_reqs: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<crate::tab::FocusRequest>>()
        .drain()
        .collect();
    assert_eq!(focus_reqs, vec![crate::tab::FocusRequest::index(1)]);

    let open_reqs: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<crate::OpenBesideRequest>>()
        .drain()
        .collect();
    assert_eq!(open_reqs.len(), 1);
    assert_eq!(open_reqs[0].pane, pane2);

    let responses: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<AgentCommandResponse>>()
        .drain()
        .collect();
    assert_eq!(responses.len(), 3);
    let ok_select = responses
        .iter()
        .find(|response| response.request_id == ok_select_id)
        .expect("ok select response");
    let inactive_select = responses
        .iter()
        .find(|response| response.request_id == inactive_select_id)
        .expect("inactive select response");
    let open = responses
        .iter()
        .find(|response| response.request_id == open_id)
        .expect("open response");
    assert_eq!(ok_select.result, AgentCommandResult::Ok);
    assert!(matches!(
        &inactive_select.result,
        AgentCommandResult::Error(msg) if msg.contains("not active")
    ));
    assert_eq!(open.result, AgentCommandResult::Ok);
}
