use super::super::*;
use crate::protocol::Stack as StackDto;
use bevy_ecs::prelude::{ChildOf, Entity};

use crate::pane::PaneBundle;
use crate::protocol as proto;
use crate::tab::Tab as LayoutTab;
use vmux_api::layout::NodeId;

use bevy_ecs::message::Messages;

use super::harness::{ApplyHarness, ReconciliationFixturePlugin, UnsavedText};

#[test]
fn competing_intents_commit_in_admission_order_and_refuse_stale_revision() {
    let mut fixture = ApplyHarness::new();
    let mut first = fixture.intent();
    first.tabs[0].name = "First".into();
    let mut second = fixture.intent();
    second.tabs[0].name = "Second".into();
    fixture.submit([1; 16], first);
    fixture.submit([2; 16], second);
    fixture.app.update();
    assert!(fixture.response([1; 16]).is_ok());
    assert!(fixture.response([2; 16]).unwrap_err().contains("revision"));
    assert_eq!(
        fixture
            .app
            .world()
            .get::<LayoutTab>(fixture.tab)
            .unwrap()
            .name,
        "First"
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<ChildOf>(fixture.stack)
            .unwrap()
            .parent(),
        fixture.pane
    );
}

#[test]
fn cancellation_precedes_mutation_and_does_not_open_content() {
    let mut fixture = ApplyHarness::new();
    let mut snapshot = fixture.intent();
    snapshot.tabs[0].name = "Canceled".into();
    snapshot.tabs.push(proto::Tab {
        id: None,
        name: "New".into(),
        is_active: false,
        root: ApplyHarness::pane(
            None,
            vec![StackDto {
                url: "https://example.com".into(),
                kind: "browser".into(),
                ..Default::default()
            }],
        ),
    });
    fixture.submit([1; 16], snapshot);
    fixture
        .app
        .world_mut()
        .write_message(LayoutApplyCancelRequest {
            request_id: [1; 16],
        });
    fixture.app.update();
    assert!(fixture.response([1; 16]).unwrap_err().contains("canceled"));
    assert_eq!(
        fixture
            .app
            .world()
            .get::<LayoutTab>(fixture.tab)
            .unwrap()
            .name,
        "Work"
    );
    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<PageOpenRequest>>()
            .is_empty()
    );
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query_filtered::<Entity, With<LayoutTab>>()
            .iter(fixture.app.world())
            .count(),
        1
    );
}

#[test]
fn wrong_live_entity_kind_refuses_the_whole_intent() {
    let mut fixture = ApplyHarness::new();
    let mut snapshot = fixture.intent();
    snapshot.tabs[0].name = "Refused".into();
    snapshot.tabs[0].root = ApplyHarness::pane(
        Some(&NodeId(NodeKind::Pane, fixture.stack.to_bits()).to_string()),
        vec![],
    );
    fixture.submit([1; 16], snapshot);
    fixture.app.update();
    assert!(
        fixture
            .response([1; 16])
            .unwrap_err()
            .contains("WrongKindForPosition")
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<LayoutTab>(fixture.tab)
            .unwrap()
            .name,
        "Work"
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<ChildOf>(fixture.stack)
            .unwrap()
            .parent(),
        fixture.pane
    );
}

#[test]
fn foreign_space_identity_refuses_without_touching_either_space() {
    let mut fixture = ApplyHarness::new();
    let foreign = fixture.app.world_mut().spawn(crate::space::Space).id();
    let tab = fixture
        .app
        .world_mut()
        .spawn((LayoutTab::default(), ChildOf(foreign)))
        .id();
    let leaf = fixture
        .app
        .world_mut()
        .spawn((PaneBundle::default(), ChildOf(tab)))
        .id();
    let mut snapshot = fixture.intent();
    snapshot.tabs[0].name = "Refused".into();
    snapshot.tabs[0].root = ApplyHarness::pane(
        Some(&NodeId(NodeKind::Pane, leaf.to_bits()).to_string()),
        vec![],
    );
    fixture.submit([1; 16], snapshot);
    fixture.app.update();
    assert!(fixture.response([1; 16]).is_err());
    assert_eq!(
        fixture
            .app
            .world()
            .get::<LayoutTab>(fixture.tab)
            .unwrap()
            .name,
        "Work"
    );
    assert_eq!(
        fixture.app.world().get::<ChildOf>(leaf).unwrap().parent(),
        tab
    );
    assert!(fixture.app.world().get_entity(fixture.stack).is_ok());
}

#[test]
fn protected_descendant_refuses_closure_before_rename_or_archive() {
    let mut fixture = ApplyHarness::new();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.stack)
        .insert(vmux_ecs::PageMetadata {
            url: "file:///work.txt".into(),
            ..Default::default()
        });
    let buffer = fixture
        .app
        .world_mut()
        .spawn((
            crate::CloseRequiresConfirmation,
            UnsavedText("unsaved".into()),
            ChildOf(fixture.stack),
        ))
        .id();
    let mut snapshot = fixture.intent();
    snapshot.tabs[0].name = "Refused".into();
    snapshot.tabs[0].root = ApplyHarness::pane(
        Some(&NodeId(NodeKind::Pane, fixture.pane.to_bits()).to_string()),
        vec![],
    );
    fixture.submit([1; 16], snapshot);
    fixture.app.update();
    assert!(
        fixture
            .response([1; 16])
            .unwrap_err()
            .contains("confirmation")
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<LayoutTab>(fixture.tab)
            .unwrap()
            .name,
        "Work"
    );
    assert_eq!(
        fixture.app.world().get::<UnsavedText>(buffer).unwrap().0,
        "unsaved"
    );
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query::<&vmux_contract::ArchivedPage>()
            .iter(fixture.app.world())
            .count(),
        0
    );
}

#[test]
fn deleting_an_omitted_page_flushes_archive_transfer_before_despawn() {
    let mut fixture = ApplyHarness::new();
    fixture.app.add_plugins(ReconciliationFixturePlugin);
    let metadata = vmux_ecs::PageMetadata {
        url: "file:///work.txt".into(),
        title: "Work".into(),
        ..Default::default()
    };
    let surface = fixture
        .app
        .world_mut()
        .spawn((crate::Browser, metadata.clone(), ChildOf(fixture.stack)))
        .id();
    let buffer = fixture
        .app
        .world_mut()
        .spawn((UnsavedText("unsaved bytes".into()), ChildOf(surface)))
        .id();
    fixture.app.world_mut().entity_mut(fixture.stack).insert((
        vmux_ecs::PageMetadata {
            url: "file:///stale-stack.txt".into(),
            ..Default::default()
        },
        crate::page_slot::Current {
            surface: Some(surface),
            metadata,
        },
    ));
    let mut snapshot = fixture.intent();
    snapshot.tabs[0].root = ApplyHarness::pane(
        Some(&NodeId(NodeKind::Pane, fixture.pane.to_bits()).to_string()),
        vec![],
    );
    fixture.submit([1; 16], snapshot);
    fixture.app.update();
    assert!(fixture.response([1; 16]).is_ok());
    assert!(fixture.app.world().get_entity(fixture.stack).is_err());
    assert!(fixture.app.world().get_entity(surface).is_err());
    let owner = fixture.app.world().get::<ChildOf>(buffer).unwrap().parent();
    assert_eq!(
        fixture
            .app
            .world()
            .get::<vmux_contract::ArchivedPage>(owner)
            .unwrap()
            .url,
        "file:///work.txt"
    );
    assert_eq!(
        fixture.app.world().get::<UnsavedText>(buffer).unwrap().0,
        "unsaved bytes"
    );
}

#[test]
fn moved_stack_preserves_unsaved_child_and_does_not_reopen_or_archive() {
    let mut fixture = ApplyHarness::new();
    let buffer = fixture
        .app
        .world_mut()
        .spawn((UnsavedText("unsaved bytes".into()), ChildOf(fixture.stack)))
        .id();
    let mut snapshot = fixture.intent();
    snapshot.tabs[0].root = ApplyHarness::pane(
        Some(&NodeId(NodeKind::Pane, fixture.pane.to_bits()).to_string()),
        vec![],
    );
    snapshot.tabs.push(proto::Tab {
        id: None,
        name: "Moved".into(),
        is_active: true,
        root: ApplyHarness::pane(
            None,
            vec![StackDto {
                id: Some(NodeId(NodeKind::Stack, fixture.stack.to_bits()).to_string()),
                ..Default::default()
            }],
        ),
    });
    fixture.submit([1; 16], snapshot);
    fixture.app.update();
    assert!(fixture.response([1; 16]).is_ok());
    let pane = fixture
        .app
        .world()
        .get::<ChildOf>(fixture.stack)
        .unwrap()
        .parent();
    assert_ne!(pane, fixture.pane);
    let tab = fixture.app.world().get::<ChildOf>(pane).unwrap().parent();
    assert_eq!(
        fixture.app.world().get::<ChildOf>(tab).unwrap().parent(),
        fixture.space
    );
    assert_eq!(
        fixture.app.world().get::<ChildOf>(buffer).unwrap().parent(),
        fixture.stack
    );
    assert_eq!(
        fixture.app.world().get::<UnsavedText>(buffer).unwrap().0,
        "unsaved bytes"
    );
    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<PageOpenRequest>>()
            .is_empty()
    );
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query::<&vmux_contract::ArchivedPage>()
            .iter(fixture.app.world())
            .count(),
        0
    );
}

#[test]
fn all_new_tabs_attach_to_captured_space_after_original_tab_is_removed() {
    let mut fixture = ApplyHarness::new();
    let snapshot = LayoutSnapshot {
        space_id: None,
        tabs: vec![proto::Tab {
            id: None,
            name: "New".into(),
            is_active: true,
            root: ApplyHarness::pane(
                None,
                vec![StackDto {
                    url: "https://example.com".into(),
                    kind: "browser".into(),
                    ..Default::default()
                }],
            ),
        }],
        focused: Default::default(),
    };
    fixture.submit([1; 16], snapshot);
    fixture.app.update();
    assert!(fixture.response([1; 16]).is_ok());
    assert!(fixture.app.world().get_entity(fixture.tab).is_err());
    let tabs: Vec<Entity> = fixture
        .app
        .world_mut()
        .query_filtered::<Entity, With<LayoutTab>>()
        .iter(fixture.app.world())
        .collect();
    assert_eq!(tabs.len(), 1);
    assert_eq!(
        fixture
            .app
            .world()
            .get::<ChildOf>(tabs[0])
            .unwrap()
            .parent(),
        fixture.space
    );
}

#[test]
fn invalid_entity_bits_and_numeric_id_aliases_refuse_without_panicking() {
    for bad in [
        "pane:4294967295".to_string(),
        NodeId(NodeKind::Pane, Entity::PLACEHOLDER.to_bits()).to_string(),
    ] {
        let mut fixture = ApplyHarness::new();
        let mut snapshot = fixture.intent();
        snapshot.tabs[0].root = ApplyHarness::pane(Some(&bad), vec![]);
        fixture.submit([1; 16], snapshot);
        fixture.app.update();
        assert!(fixture.response([1; 16]).is_err());
        assert!(fixture.app.world().get_entity(fixture.stack).is_ok());
    }
    let mut fixture = ApplyHarness::new();
    let mut snapshot = fixture.intent();
    let id = NodeId(NodeKind::Pane, fixture.pane.to_bits()).to_string();
    let alias = format!("pane:0{}", fixture.pane.to_bits());
    snapshot.tabs[0].root = ApplyHarness::split(
        None,
        vec![
            ApplyHarness::pane(Some(&id), vec![]),
            ApplyHarness::pane(Some(&alias), vec![]),
        ],
        vec![],
    );
    fixture.submit([1; 16], snapshot);
    fixture.app.update();
    assert!(
        fixture
            .response([1; 16])
            .unwrap_err()
            .contains("DuplicateId")
    );
    assert!(fixture.app.world().get_entity(fixture.stack).is_ok());
}
