use bevy_ecs::message::Messages;
use bevy_ecs::prelude::{ResMut, Resource};
use vmux_api::BuiltinIcon;
use vmux_api::address::AddressEffectMatch;
use vmux_ecs::UiState;
use vmux_ecs::page::PagePlacement;

use super::*;

#[derive(Resource, Default)]
struct Effects(Vec<(Entity, AddressEffect)>);

fn record(event: On<UiStateWrite<PageAddressUiState>>, mut effects: ResMut<Effects>) {
    if let Some(effect) = &event.update.effect {
        effects.0.push((event.webview, effect.clone()));
    }
}

struct Trail {
    app: App,
    stack: Entity,
    page: Entity,
}

impl Trail {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins(AddressPlugin)
            .init_resource::<Effects>()
            .add_observer(record);
        let stack = app.world_mut().spawn_empty().id();
        let page = app
            .world_mut()
            .spawn((
                HostsPage,
                ChildOf(stack),
                PageMetadata {
                    url: "vmux://projects/one".into(),
                    ..Default::default()
                },
            ))
            .id();
        Self { app, stack, page }
    }

    fn declare(&mut self, url: &'static str, title: &'static str, subtree: bool) {
        self.app.world_mut().spawn(PageManifest {
            route: url,
            url,
            asset_host: "projects",
            owns_subtree: subtree,
            title,
            title_message_id: None,
            replaces_command: None,
            keywords: &[],
            icon: None,
            command_bar: true,
            startup: false,
            reports_title: false,
            placement: PagePlacement::DEFAULT,
        });
    }

    fn publish(&mut self, url: &str, label: &str) {
        self.app.world_mut().trigger(UiEvent {
            page: self.page,
            payload: PageAddressPublish {
                address: PageAddress {
                    owner: self.stack.to_bits(),
                    url: url.into(),
                    current: AddressOption {
                        label: label.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            },
        });
        self.app.world_mut().flush();
    }

    fn address(&self) -> PageAddress {
        self.app
            .world()
            .get::<AddressContribution>(self.page)
            .unwrap()
            .0
            .clone()
    }

    fn select(&mut self, revision: u64, url: &str, intent: AddressIntent) {
        self.app.world_mut().trigger(AddressIntentRequest {
            entity: self.page,
            revision,
            url: url.into(),
            intent,
        });
        self.app.world_mut().flush();
    }
}

#[test]
fn registered_routes_supply_setup_breadcrumbs_and_reject_stale_page_labels() {
    let mut trail = Trail::new();
    let url = "vmux://start/onboarding/agent";
    trail
        .app
        .world_mut()
        .get_mut::<PageMetadata>(trail.page)
        .unwrap()
        .url = url.into();
    trail.declare("vmux://start/", "Start", false);
    trail.declare("vmux://start/onboarding/agent", "Setup Agent", false);
    let world = trail.app.world_mut();
    let mut pages = world.query::<&mut PageManifest>();
    for mut page in pages.iter_mut(world) {
        page.title_message_id = Some(if page.url == url {
            "onboarding-setup"
        } else {
            "start-title"
        });
    }
    trail.app.update();
    let address = trail.address();
    assert_eq!(address.url, url);
    assert_eq!(address.current.label_key, "onboarding-setup");
    assert_eq!(address.fixed.len(), 1);
    assert_eq!(address.fixed[0].entry.label, "Start");
    assert_eq!(
        address.fixed[0].entry.intent,
        Some(AddressIntent::Navigate {
            url: "vmux://start/".into()
        })
    );
    let revision = address.revision;
    for _ in 0..2 {
        trail.app.world_mut().trigger(UiEvent {
            page: trail.page,
            payload: PageAddressPublish {
                address: PageAddress {
                    url: url.into(),
                    current: AddressOption {
                        label: "Sessions".into(),
                        intent: Some(AddressIntent::Navigate {
                            url: "vmux://sessions/".into(),
                        }),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            },
        });
        trail.app.world_mut().flush();
        assert_eq!(trail.address().current.label_key, "onboarding-setup");
        assert_eq!(trail.address().revision, revision);
    }
}

#[test]
fn routes_project_the_nearest_declaration_and_replace_stale_page_data() {
    let mut trail = Trail::new();
    trail.declare("vmux://projects/", "Projects", true);
    trail.declare("vmux://projects/one", "One", false);
    trail.app.update();
    assert_eq!(trail.address().current.label, "One");
    let revision = trail.address().revision;
    trail.app.update();
    assert_eq!(trail.address().revision, revision);
    let mut dynamic = trail.address();
    dynamic.current.label = "External projection".into();
    trail
        .app
        .world_mut()
        .entity_mut(trail.page)
        .insert(AddressContribution(dynamic));
    trail.app.update();
    assert_eq!(trail.address().current.label, "External projection");
    trail.publish("vmux://projects/other", "Forged");
    assert_eq!(trail.address().current.label, "External projection");
    trail.publish("vmux://projects/one", "Dynamic");
    assert_eq!(trail.address().owner, trail.page.to_bits());
    assert_eq!(trail.address().current.label, "Dynamic");
    let revision = trail.address().revision;
    trail.publish("vmux://projects/one", "Dynamic");
    trail.app.update();
    assert_eq!(trail.address().revision, revision);
    trail
        .app
        .world_mut()
        .get_mut::<PageMetadata>(trail.page)
        .unwrap()
        .url = "vmux://projects/two".into();
    trail.app.update();
    assert_eq!(trail.address().current.label, "Projects");
    assert!(trail.address().revision > revision);
}

#[test]
fn scoped_navigation_keeps_the_feature_trail_until_its_next_projection() {
    let mut trail = Trail::new();
    trail.declare("vmux://projects/", "Projects", true);
    trail.declare("vmux://vm/docker/containers", "Containers", true);
    let account = "vmux://vm/docker/containers/groups/cloud/containers/account/info";
    let postgres = "vmux://vm/docker/containers/groups/cloud/containers/postgres/info";
    trail.app.world_mut().entity_mut(trail.page).insert((
        PageMetadata {
            url: account.into(),
            ..Default::default()
        },
        AddressScope::from("vmux://vm/"),
    ));
    trail.publish(account, "account");
    let revision = trail.address().revision;
    trail
        .app
        .world_mut()
        .get_mut::<PageMetadata>(trail.page)
        .unwrap()
        .url = postgres.into();
    trail.app.update();
    assert_eq!(trail.address().current.label, "account");
    assert_eq!(trail.address().url, postgres);
    assert!(trail.address().revision > revision);
    trail.publish(postgres, "postgres");
    assert_eq!(trail.address().current.label, "postgres");
    trail
        .app
        .world_mut()
        .get_mut::<PageMetadata>(trail.page)
        .unwrap()
        .url = "vmux://projects/two".into();
    trail.app.update();
    assert_eq!(trail.address().current.label, "Projects");
}

#[test]
fn registered_address_scope_plugin_retains_published_trail_across_scoped_routes() {
    let mut trail = Trail::new();
    trail
        .app
        .add_plugins(crate::address_scope::AddressScopePlugin {
            scope: "vmux://vm/",
        });
    trail.declare("vmux://projects/", "Projects", true);
    trail.declare("vmux://vm/docker/containers", "Containers", true);
    let account = "vmux://vm/docker/containers/groups/cloud/containers/account/info";
    let postgres = "vmux://vm/docker/containers/groups/cloud/containers/postgres/info";
    trail
        .app
        .world_mut()
        .entity_mut(trail.page)
        .insert(PageMetadata {
            url: account.into(),
            ..Default::default()
        });
    trail.publish(account, "account");
    let revision = trail.address().revision;
    trail
        .app
        .world_mut()
        .get_mut::<PageMetadata>(trail.page)
        .unwrap()
        .url = postgres.into();
    trail.app.update();
    assert_eq!(trail.address().current.label, "account");
    assert_eq!(trail.address().url, postgres);
    assert!(trail.address().revision > revision);
}

#[test]
fn fragment_updates_retain_the_page_header_and_update_its_source_identity() {
    let mut trail = Trail::new();
    trail.declare("vmux://projects/", "Projects", true);
    trail.publish("vmux://projects/one", "Repository and branch");
    let revision = trail.address().revision;

    trail
        .app
        .world_mut()
        .get_mut::<PageMetadata>(trail.page)
        .unwrap()
        .url = "vmux://projects/one#file".into();
    trail.app.update();

    assert_eq!(trail.address().current.label, "Repository and branch");
    assert_eq!(trail.address().url, "vmux://projects/one#file");
    assert!(trail.address().revision > revision);
    trail
        .app
        .world_mut()
        .get_mut::<PageMetadata>(trail.page)
        .unwrap()
        .url = "vmux://projects/two".into();
    trail.app.update();
    assert_eq!(trail.address().current.label, "Projects");
}

#[test]
fn navigation_uses_the_known_breadcrumb_choice_before_the_page_publishes() {
    let mut trail = Trail::new();
    trail.declare("vmux://tools/", "Tools", true);
    trail
        .app
        .world_mut()
        .get_mut::<PageMetadata>(trail.page)
        .unwrap()
        .url = "vmux://tools/acp".into();
    let option = AddressOption {
        label: "Extensions".into(),
        icon: Some(BuiltinIcon::Toolbox),
        intent: Some(AddressIntent::Navigate {
            url: "vmux://tools/extensions".into(),
        }),
        ..Default::default()
    };
    trail.app.world_mut().trigger(UiEvent {
        page: trail.page,
        payload: PageAddressPublish {
            address: PageAddress {
                url: "vmux://tools/acp".into(),
                current: AddressOption {
                    label: "Tools".into(),
                    ..Default::default()
                },
                fixed: vec![AddressCrumb {
                    entry: AddressOption {
                        label: "ACP Agents".into(),
                        ..Default::default()
                    },
                    options: vec![option.clone()],
                    ..Default::default()
                }],
                ..Default::default()
            },
        },
    });
    trail.app.world_mut().flush();
    let previous = trail.address();
    trail
        .app
        .world_mut()
        .get_mut::<PageMetadata>(trail.page)
        .unwrap()
        .url = "vmux://tools/extensions".into();

    trail.app.update();

    let address = trail.address();
    assert_eq!(address.current.label, "Tools");
    assert_eq!(address.fixed[0].entry, option);
    assert_eq!(address.url, "vmux://tools/extensions");
    assert!(address.revision > previous.revision);
    trail.app.update();
    assert_eq!(trail.address(), address);
}

#[test]
fn intents_reject_stale_sources_and_route_navigation_to_the_owning_stack() {
    let mut trail = Trail::new();
    trail.publish("vmux://projects/one", "One");
    let revision = trail.address().revision;
    let target = "vmux://sessions/";
    let navigate = AddressIntent::Navigate { url: target.into() };
    trail.select(revision + 1, "vmux://projects/one", navigate.clone());
    trail.select(revision, "vmux://projects/two", navigate.clone());
    assert_eq!(
        trail
            .app
            .world_mut()
            .resource_mut::<Messages<PageOpenRequest>>()
            .drain()
            .count(),
        0
    );
    trail.select(revision, "vmux://projects/one", navigate);
    let requests: Vec<_> = trail
        .app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .collect();
    assert_eq!(requests.len(), 1);
    assert!(matches!(requests[0].target, PageOpenTarget::Stack(stack) if stack == trail.stack));
    assert_eq!(requests[0].url, target);
    let intent = AddressIntent::Section {
        id: "appearance".into(),
    };
    trail.select(revision, "vmux://projects/one", intent.clone());
    let effects = &trail.app.world().resource::<Effects>().0;
    assert_eq!(effects.len(), 1);
    assert_eq!(effects[0].0, trail.page);
    assert_eq!(effects[0].1.intent, intent);
    assert_eq!(effects[0].1.revision, 1);
    assert!(bool::from(AddressEffectMatch(
        &effects[0].1,
        &trail.address(),
    )));
    assert!(
        trail
            .app
            .world()
            .get::<UiState<PageAddressUiState>>(trail.stack)
            .is_none()
    );
}

#[test]
fn effects_keep_page_local_order_across_contribution_replacement() {
    let mut trail = Trail::new();
    trail.publish("vmux://projects/one", "One");
    let first = trail.page;
    let revision = trail.address().revision;
    for id in ["one", "two"] {
        trail.select(
            revision,
            "vmux://projects/one",
            AddressIntent::Section { id: id.into() },
        );
    }
    let second = trail
        .app
        .world_mut()
        .spawn((
            HostsPage,
            ChildOf(trail.stack),
            PageMetadata {
                url: "vmux://projects/two".into(),
                ..Default::default()
            },
        ))
        .id();
    trail.page = second;
    trail.publish("vmux://projects/two", "Two");
    trail.select(
        trail.address().revision,
        "vmux://projects/two",
        AddressIntent::Section { id: "other".into() },
    );
    trail.page = first;
    trail.publish("vmux://projects/one", "Renamed");
    trail.select(
        trail.address().revision,
        "vmux://projects/one",
        AddressIntent::Section { id: "three".into() },
    );
    let effects = &trail.app.world().resource::<Effects>().0;
    let delivered: Vec<_> = effects
        .iter()
        .map(|(owner, effect)| (*owner, effect.revision))
        .collect();
    assert_eq!(delivered, [(first, 1), (first, 2), (second, 1), (first, 3)]);
}
