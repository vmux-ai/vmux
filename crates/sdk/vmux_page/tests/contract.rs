use vmux_api::BinEvent;
use vmux_page::Page;

#[vmux_api::ui_state(Default, Eq)]
struct CounterState {
    count: i32,
}

#[vmux_api::ui_state(Default, Eq)]
struct BannerState {
    text: String,
}

#[vmux_api::ui_event(Eq)]
struct IncrementEvent {
    delta: i32,
}

#[vmux_api::ui_event(Eq)]
struct ResetEvent;

fn empty_view() -> dioxus_core::Element {
    dioxus_core::VNode::empty()
}

#[test]
fn page_with_contract_derives_deduplicated_state_and_event_permissions() {
    static SINGLE: Page = Page {
        url: "app://single/",
        component: empty_view,
        title: "Single",
        permissions: vmux_page::ContractBinding::<CounterState, IncrementEvent>::PERMISSIONS,
        contract: vmux_page::ContractBinding::<CounterState, IncrementEvent>::INSTALL,
        ..Page::DEFAULT
    };
    static MULTI: Page = Page {
        url: "app://multi/",
        component: empty_view,
        owns_subtree: true,
        permissions: vmux_page::ContractBinding::<
            (CounterState, BannerState),
            (IncrementEvent, ResetEvent),
        >::PERMISSIONS,
        contract: vmux_page::ContractBinding::<
            (CounterState, BannerState),
            (IncrementEvent, ResetEvent),
        >::INSTALL,
        ..Page::DEFAULT
    };
    static DEDUPED: Page = Page {
        url: "app://deduped/",
        component: empty_view,
        permissions: vmux_page::ContractBinding::<
            (CounterState, CounterState),
            (IncrementEvent, IncrementEvent),
        >::PERMISSIONS,
        contract: vmux_page::ContractBinding::<
            (CounterState, CounterState),
            (IncrementEvent, IncrementEvent),
        >::INSTALL,
        ..Page::DEFAULT
    };
    static STATE_ONLY: Page = Page {
        url: "app://state-only/",
        component: empty_view,
        permissions: vmux_page::ContractBinding::<CounterState, ()>::PERMISSIONS,
        contract: vmux_page::ContractBinding::<CounterState, ()>::INSTALL,
        ..Page::DEFAULT
    };
    static EVENTS_ONLY: Page = Page {
        url: "app://events-only/",
        component: empty_view,
        permissions: vmux_page::ContractBinding::<(), IncrementEvent>::PERMISSIONS,
        contract: vmux_page::ContractBinding::<(), IncrementEvent>::INSTALL,
        ..Page::DEFAULT
    };
    static EMPTY: Page = Page {
        url: "app://empty/",
        component: empty_view,
        permissions: vmux_page::ContractBinding::<(), ()>::PERMISSIONS,
        contract: vmux_page::ContractBinding::<(), ()>::INSTALL,
        ..Page::DEFAULT
    };

    assert_eq!(
        SINGLE.permissions,
        &[CounterState::PERMISSION, IncrementEvent::PERMISSION]
    );
    assert_eq!(
        MULTI.permissions,
        &[
            CounterState::PERMISSION,
            BannerState::PERMISSION,
            IncrementEvent::PERMISSION,
            ResetEvent::PERMISSION,
        ]
    );
    assert_eq!(
        vmux_api::UiEventPermissions::from(&MULTI),
        vmux_api::UiEventPermissions {
            url: "app://multi/",
            owns_subtree: true,
            permissions: &[
                CounterState::PERMISSION,
                BannerState::PERMISSION,
                IncrementEvent::PERMISSION,
                ResetEvent::PERMISSION,
            ],
        }
    );
    assert_eq!(
        DEDUPED.permissions,
        &[CounterState::PERMISSION, IncrementEvent::PERMISSION]
    );
    assert_eq!(STATE_ONLY.permissions, &[CounterState::PERMISSION]);
    assert_eq!(EVENTS_ONLY.permissions, &[IncrementEvent::PERMISSION]);
    assert_eq!(EMPTY.permissions, &[] as &[&str]);
}

#[cfg(feature = "host")]
mod host_tests {
    use bevy_app::App;
    use bevy_ecs::prelude::{On, ResMut, Resource};
    use rkyv::rancor;
    use vmux_api::{BinEvent, UiStateFrame};
    use vmux_ecs::{
        PageMetadata, RegisteredUiPermissions, UiEmitEvent, UiEvent, UiIpcEpoch, UiIpcEventPlugin,
        UiIpcGeneration, UiIpcNavigationRevision, UiIpcReady, UiReceiveRaw, UiStatePlugin,
        UiStateWrite, UiStateWriter,
    };
    use vmux_flex::FlexPlugin;
    use vmux_page::{
        HostedPage, HostedPagePlugin, Page, PageContractPlugin, PageHostMode, PagePlugin,
    };
    use vmux_test::TestCorePlugins;

    use super::{CounterState, IncrementEvent, ResetEvent, empty_view};

    #[vmux_api::ui_state(Default, Eq)]
    struct UnauthorizedState {
        secret: u32,
    }

    #[vmux_api::ui_event(Eq)]
    struct UnauthorizedEvent {
        secret: u32,
    }

    #[derive(Resource, Default)]
    struct RecordedEvents {
        increments: Vec<i32>,
        resets: usize,
        unauthorized: Vec<u32>,
    }

    #[derive(Resource, Default)]
    struct CapturedEmits(Vec<(&'static str, Vec<u8>)>);

    fn on_increment(
        trigger: On<UiEvent<IncrementEvent>>,
        mut recorded: ResMut<RecordedEvents>,
        mut writer: UiStateWriter<CounterState>,
    ) {
        let delta = trigger.event().delta;
        recorded.increments.push(delta);
        let total: i32 = recorded.increments.iter().sum();
        writer.push(trigger.event().page, CounterState { count: total });
    }

    fn on_reset(trigger: On<UiEvent<ResetEvent>>, mut recorded: ResMut<RecordedEvents>) {
        let _ = trigger.event().page;
        recorded.resets += 1;
    }

    fn on_unauthorized(
        trigger: On<UiEvent<UnauthorizedEvent>>,
        mut recorded: ResMut<RecordedEvents>,
    ) {
        recorded.unauthorized.push(trigger.event().secret);
    }

    fn capture_emit(trigger: On<UiEmitEvent>, mut captured: ResMut<CapturedEmits>) {
        captured.0.push((
            trigger.event().id,
            trigger.event().payload.as_ref().to_vec(),
        ));
    }

    #[test]
    fn page_plugin_with_contract_authorizes_ui_state_and_events_and_rejects_unauthorized() {
        static CONTRACT_PAGE: Page = Page { url: "app://contract-counter/", component: empty_view, title: "Contract Counter", permissions: vmux_page::ContractBinding::<CounterState, (IncrementEvent, ResetEvent)>::PERMISSIONS, contract: vmux_page::ContractBinding::<CounterState, (IncrementEvent, ResetEvent)>::INSTALL, ..Page::DEFAULT };

        let mut app = App::new();
        app.add_plugins((
            TestCorePlugins,
            PagePlugin::in_pane(&CONTRACT_PAGE),
            UiIpcEventPlugin::<UnauthorizedEvent>::default(),
            UiStatePlugin::<UnauthorizedState>::default(),
        ))
        .init_resource::<RecordedEvents>()
        .init_resource::<CapturedEmits>()
        .add_observer(on_increment)
        .add_observer(on_reset)
        .add_observer(on_unauthorized)
        .add_observer(capture_emit);

        let page = app
            .world_mut()
            .spawn((
                PageMetadata {
                    url: "app://contract-counter/".into(),
                    title: "Contract Counter".into(),
                    ..Default::default()
                },
                UiIpcGeneration(1),
                UiIpcNavigationRevision(1),
                UiIpcEpoch(1),
                UiIpcReady,
            ))
            .id();
        app.update();

        let registered = app.world().resource::<RegisteredUiPermissions>();
        for expected in [
            CounterState::PERMISSION,
            IncrementEvent::PERMISSION,
            ResetEvent::PERMISSION,
        ] {
            assert!(
                registered.0.iter().any(|slice| slice.contains(&expected)),
                "expected {expected} to be registered by Page::with_contract"
            );
        }

        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://contract-counter/",
            (1, 1, 1),
            &IncrementEvent { delta: 5 },
        ));
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://contract-counter/",
            (1, 1, 1),
            &ResetEvent,
        ));
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://contract-counter/",
            (1, 1, 1),
            &UnauthorizedEvent { secret: 99 },
        ));
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://other/",
            (1, 1, 1),
            &IncrementEvent { delta: 100 },
        ));
        app.world_mut()
            .trigger(UiStateWrite::<UnauthorizedState>::from_event(
                page,
                &UnauthorizedState { secret: 42 },
            ));
        app.update();

        let recorded = app.world().resource::<RecordedEvents>();
        assert_eq!(recorded.increments, vec![5]);
        assert_eq!(recorded.resets, 1);
        assert!(recorded.unauthorized.is_empty());

        let captured = app.world().resource::<CapturedEmits>();
        assert_eq!(captured.0.len(), 1);
        assert_eq!(captured.0[0].0, CounterState::id());
        let frame = rkyv::from_bytes::<UiStateFrame<CounterState, CounterState>, rancor::Error>(
            &captured.0[0].1,
        )
        .expect("decode emitted state frame");
        assert_eq!(frame, UiStateFrame::Snapshot(CounterState { count: 5 }));
    }

    #[test]
    fn page_plugin_builder_with_contract_authorizes_plain_page_document_and_alias() {
        static PLAIN_PAGE: Page = Page {
            document_url: Some("app://plain-doc/"),
            ..Page {
                url: "app://plain/",
                component: empty_view,
                owns_subtree: true,
                ..Page::DEFAULT
            }
        };
        static ALIAS_PAGE: Page = Page {
            url: "app://plain-alias/",
            component: empty_view,
            ..Page::DEFAULT
        };

        let mut app = App::new();
        app.add_plugins((
            TestCorePlugins,
            PagePlugin::in_pane(&PLAIN_PAGE)
                .with_alias(&ALIAS_PAGE)
                .with_contract::<CounterState, IncrementEvent>(),
            UiIpcEventPlugin::<UnauthorizedEvent>::default(),
        ))
        .init_resource::<RecordedEvents>()
        .add_observer(on_increment)
        .add_observer(on_unauthorized);

        let page = app
            .world_mut()
            .spawn((
                PageMetadata {
                    url: "app://plain/sub".into(),
                    ..Default::default()
                },
                UiIpcGeneration(1),
                UiIpcNavigationRevision(1),
                UiIpcEpoch(1),
                UiIpcReady,
            ))
            .id();
        app.update();

        for (url, delta) in [
            ("app://plain/sub", 2),
            ("app://plain-doc/sub", 3),
            ("app://plain-alias/", 4),
        ] {
            app.world_mut().write_message(UiReceiveRaw::from_event(
                page,
                url,
                (1, 1, 1),
                &IncrementEvent { delta },
            ));
            app.world_mut().write_message(UiReceiveRaw::from_event(
                page,
                url,
                (1, 1, 1),
                &UnauthorizedEvent { secret: 7 },
            ));
        }
        app.update();

        let recorded = app.world().resource::<RecordedEvents>();
        assert_eq!(recorded.increments, vec![2, 3, 4]);
        assert!(recorded.unauthorized.is_empty());
    }

    #[test]
    fn page_contract_plugin_with_hosted_page_round_trips_state_and_rejects_unauthorized() {
        static HOSTED_CONTRACT_PAGE: Page = Page {
            url: "app://hosted-contract/",
            component: empty_view,
            title: "Hosted Contract",
            permissions: vmux_page::ContractBinding::<CounterState, IncrementEvent>::PERMISSIONS,
            contract: vmux_page::ContractBinding::<CounterState, IncrementEvent>::INSTALL,
            ..Page::DEFAULT
        };

        let mut app = App::new();
        app.add_plugins((
            TestCorePlugins,
            FlexPlugin,
            HostedPagePlugin {
                mode: PageHostMode::Headless,
                ..Default::default()
            },
            PageContractPlugin::for_page(&HOSTED_CONTRACT_PAGE),
            UiIpcEventPlugin::<UnauthorizedEvent>::default(),
            UiStatePlugin::<UnauthorizedState>::default(),
        ))
        .init_resource::<RecordedEvents>()
        .init_resource::<CapturedEmits>()
        .add_observer(on_increment)
        .add_observer(on_unauthorized)
        .add_observer(capture_emit);

        let page = app
            .world_mut()
            .spawn(HostedPage::from(&HOSTED_CONTRACT_PAGE))
            .id();
        app.update();

        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://hosted-contract/",
            (1, 1, 1),
            &IncrementEvent { delta: 7 },
        ));
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://hosted-contract/",
            (1, 1, 1),
            &UnauthorizedEvent { secret: 1 },
        ));
        app.world_mut()
            .trigger(UiStateWrite::<UnauthorizedState>::from_event(
                page,
                &UnauthorizedState { secret: 9 },
            ));
        app.update();

        let recorded = app.world().resource::<RecordedEvents>();
        assert_eq!(recorded.increments, vec![7]);
        assert!(recorded.unauthorized.is_empty());

        let captured = app.world().resource::<CapturedEmits>();
        assert_eq!(captured.0.len(), 1);
        assert_eq!(captured.0[0].0, CounterState::id());
        let frame = rkyv::from_bytes::<UiStateFrame<CounterState, CounterState>, rancor::Error>(
            &captured.0[0].1,
        )
        .expect("decode hosted contract state frame");
        assert_eq!(frame, UiStateFrame::Snapshot(CounterState { count: 7 }));
    }
}
