use super::*;

#[test]
fn denied_page_retries_its_latest_snapshot_after_permission_arrives() {
    let mut app = App::new();
    app.add_plugins(UiStatePlugin::<SnapshotState>::default())
        .init_resource::<SnapshotEmitted>()
        .add_observer(record_snapshot);
    let entity = app.world_mut().spawn_empty().id();
    let mut browsers = Browsers::default();
    browsers.set_externally_hosted(entity);
    app.world_mut().insert_non_send(browsers);
    ReadyPage::identify(&mut app, entity, "vmux://snapshot/");
    app.world_mut()
        .trigger(UiStateWrite::<SnapshotState>::from_event(
            entity,
            &SnapshotState { value: 7 },
        ));

    app.update();

    assert!(app.world().resource::<SnapshotEmitted>().frames.is_empty());
    assert!(
        app.world()
            .resource::<UiStateDirty<SnapshotState>>()
            .entities
            .is_empty()
    );

    ReadyPage::allow::<SnapshotState>(&mut app, "vmux://snapshot/");
    app.update();

    let emitted = app.world().resource::<SnapshotEmitted>();
    assert_eq!(emitted.frames.len(), 1);
    assert_eq!(emitted.state.value, 7);
}

#[test]
fn reopened_patch_state_seeds_from_the_cached_snapshot() {
    let mut app = App::new();
    app.add_plugins(UiStatePlugin::<PatchState>::default())
        .init_resource::<PatchEmitted>()
        .add_observer(record_patch_state);
    let first = app
        .world_mut()
        .spawn(crate::PageMetadata {
            url: "vmux://cached-patch/".into(),
            ..Default::default()
        })
        .id();
    let mut browsers = Browsers::default();
    browsers.set_externally_hosted(first);
    app.world_mut().insert_non_send(browsers);
    ReadyPage::authorize::<PatchState>(&mut app, first, "vmux://cached-patch/");
    app.world_mut()
        .trigger(UiStateWrite::<PatchState>::from_event(first, &7u32));
    app.update();
    app.world_mut().entity_mut(first).despawn();

    let reopened = app
        .world_mut()
        .spawn(crate::PageMetadata {
            url: "vmux://cached-patch/".into(),
            ..Default::default()
        })
        .id();
    app.world_mut()
        .non_send_mut::<Browsers>()
        .set_externally_hosted(reopened);
    ReadyPage::authorize::<PatchState>(&mut app, reopened, "vmux://cached-patch/");
    app.world_mut()
        .trigger(UiStateWrite::<PatchState>::from_event(
            reopened,
            &String::from("ready"),
        ));
    app.update();

    let state = &app.world().resource::<PatchEmitted>().0[0];
    assert_eq!(state.first, 7);
    assert_eq!(state.second, "ready");
}

#[test]
fn direct_writer_keeps_same_frame_updates_when_state_is_missing() {
    let mut app = App::new();
    app.add_plugins(UiStatePlugin::<PatchState>::default())
        .init_resource::<PatchEmitted>()
        .add_observer(record_patch_state)
        .add_systems(Update, push_patch_state);
    let entity = app.world_mut().spawn_empty().id();
    app.insert_resource(PatchTarget(entity));
    let mut browsers = Browsers::default();
    browsers.set_externally_hosted(entity);
    app.world_mut().insert_non_send(browsers);
    ReadyPage::authorize::<PatchState>(&mut app, entity, "vmux://patch/");

    app.update();

    let emitted = app.world().resource::<PatchEmitted>();
    assert_eq!(emitted.0.len(), 1);
    assert_eq!(emitted.0[0].first, 7);
    assert_eq!(emitted.0[0].second, "ready");
}

#[test]
fn route_change_keeps_pending_updates_with_the_previous_route() {
    let mut app = App::new();
    app.add_plugins(UiStatePlugin::<PatchState>::default());
    let entity = app
        .world_mut()
        .spawn((
            crate::PageMetadata {
                url: "vmux://previous/".into(),
                ..Default::default()
            },
            UiState::<PatchState>::default(),
        ))
        .id();

    app.world_mut()
        .trigger(UiStateWrite::<PatchState>::from_event(entity, &7u32));
    app.world_mut()
        .get_mut::<crate::PageMetadata>(entity)
        .unwrap()
        .url = "vmux://next/".into();
    app.world_mut()
        .trigger(UiStateWrite::<PatchState>::from_event(
            entity,
            &String::from("ready"),
        ));

    let previous = app
        .world_mut()
        .resource_mut::<UiStateCache<PatchState>>()
        .get("vmux://previous/")
        .unwrap();
    assert_eq!(previous.first, 7);
    assert!(previous.second.is_empty());
    let current = app.world().get::<UiState<PatchState>>(entity).unwrap();
    assert_eq!(current.updates.len(), 1);
    let current = PatchState::from_updates(current.retained.clone(), current.updates.clone());
    assert_eq!(current.first, 0);
    assert_eq!(current.second, "ready");
}

#[test]
fn route_change_never_emits_the_previous_route_updates() {
    let mut app = App::new();
    app.add_plugins(UiStatePlugin::<PatchState>::default())
        .init_resource::<PatchEmitted>()
        .add_observer(record_patch_state);
    let entity = app
        .world_mut()
        .spawn((
            crate::PageMetadata {
                url: "vmux://previous/".into(),
                ..Default::default()
            },
            UiState::<PatchState>::default(),
        ))
        .id();
    let mut browsers = Browsers::default();
    browsers.set_externally_hosted(entity);
    app.world_mut().insert_non_send(browsers);
    ReadyPage::authorize::<PatchState>(&mut app, entity, "vmux://previous/");
    ReadyPage::allow::<PatchState>(&mut app, "vmux://next/");

    app.world_mut()
        .trigger(UiStateWrite::<PatchState>::from_event(entity, &7u32));
    app.world_mut()
        .get_mut::<crate::PageMetadata>(entity)
        .unwrap()
        .url = "vmux://next/".into();
    app.update();

    assert!(app.world().resource::<PatchEmitted>().0.is_empty());
    let previous = app
        .world_mut()
        .resource_mut::<UiStateCache<PatchState>>()
        .get("vmux://previous/")
        .unwrap();
    assert_eq!(previous.first, 7);
}

#[test]
fn rejected_delivery_retries_with_a_bounded_snapshot_replay() {
    let mut app = App::new();
    app.add_plugins(UiStatePlugin::<SnapshotState>::default())
        .init_resource::<RejectedEmitted>()
        .add_observer(reject_snapshot);
    let entity = app.world_mut().spawn_empty().id();
    let mut browsers = Browsers::default();
    browsers.set_externally_hosted(entity);
    app.world_mut().insert_non_send(browsers);
    ReadyPage::authorize::<SnapshotState>(&mut app, entity, "vmux://snapshot/");
    app.world_mut()
        .trigger(UiStateWrite::<SnapshotState>::from_event(
            entity,
            &SnapshotState { value: 7 },
        ));

    for _ in 0..4 {
        app.update();
    }

    assert_eq!(app.world().resource::<RejectedEmitted>().0, 3);
    assert!(
        app.world()
            .resource::<UiStateDirty<SnapshotState>>()
            .entities
            .is_empty()
    );
    let state = app.world().get::<UiState<SnapshotState>>(entity).unwrap();
    assert!(!state.synced);
    assert!(state.pending_snapshot);
    assert!(state.pending.is_some());
}

#[test]
fn rejected_delivery_retries_the_same_transient_snapshot() {
    let mut app = App::new();
    app.add_plugins(UiStatePlugin::<TransientState>::default())
        .init_resource::<TransientDelivery>()
        .add_observer(record_transient);
    let entity = app.world_mut().spawn_empty().id();
    let mut browsers = Browsers::default();
    browsers.set_externally_hosted(entity);
    app.world_mut().insert_non_send(browsers);
    ReadyPage::authorize::<TransientState>(&mut app, entity, "vmux://transient/");
    app.world_mut()
        .trigger(UiStateWrite::<TransientState>::from_event(
            entity,
            &TransientStatePatch {
                reveal: Some("target".into()),
                ..Default::default()
            },
        ));

    app.update();
    app.world_mut().resource_mut::<TransientDelivery>().accept = true;
    app.update();

    let delivery = app.world().resource::<TransientDelivery>();
    assert_eq!(delivery.frames.len(), 2);
    for frame in &delivery.frames {
        let UiStateFrame::Snapshot(state) = frame else {
            panic!("expected snapshot");
        };
        assert_eq!(state.reveal.as_deref(), Some("target"));
    }
    let state = app.world().get::<UiState<TransientState>>(entity).unwrap();
    assert_eq!(state.current().unwrap().reveal, None);
    assert!(state.synced);
}

#[test]
fn blocked_delivery_keeps_transient_updates_until_unblocked() {
    let mut app = App::new();
    app.add_plugins(UiStatePlugin::<TransientState>::default())
        .init_resource::<TransientDelivery>()
        .add_observer(record_transient);
    app.world_mut().resource_mut::<TransientDelivery>().accept = true;
    let entity = app.world_mut().spawn(BinIpcBlocked).id();
    let mut browsers = Browsers::default();
    browsers.set_externally_hosted(entity);
    app.world_mut().insert_non_send(browsers);
    ReadyPage::authorize::<TransientState>(&mut app, entity, "vmux://transient/");
    app.world_mut()
        .trigger(UiStateWrite::<TransientState>::from_event(
            entity,
            &TransientStatePatch {
                reveal: Some("target".into()),
                ..Default::default()
            },
        ));

    app.update();
    assert!(
        app.world()
            .resource::<TransientDelivery>()
            .frames
            .is_empty()
    );

    app.world_mut().entity_mut(entity).remove::<BinIpcBlocked>();
    app.update();

    let delivery = app.world().resource::<TransientDelivery>();
    assert_eq!(delivery.frames.len(), 1);
    let UiStateFrame::Snapshot(state) = &delivery.frames[0] else {
        panic!("expected snapshot");
    };
    assert_eq!(state.reveal.as_deref(), Some("target"));
}

#[test]
fn restore_discards_the_interrupted_route_state() {
    let mut app = App::new();
    app.add_plugins(UiStatePlugin::<PatchState>::default())
        .add_systems(Update, restore_patch_state);
    let entity = app
        .world_mut()
        .spawn((
            crate::PageMetadata {
                url: "vmux://interrupted/".into(),
                ..Default::default()
            },
            UiState::<PatchState>::default(),
        ))
        .id();
    app.world_mut()
        .trigger(UiStateWrite::<PatchState>::from_event(entity, &11u32));
    app.insert_resource(RestoreTarget(entity));

    app.update();

    assert!(
        app.world_mut()
            .resource_mut::<UiStateCache<PatchState>>()
            .get("vmux://interrupted/")
            .is_none()
    );
    let state = app.world().get::<UiState<PatchState>>(entity).unwrap();
    assert_eq!(state.key.as_deref(), Some("vmux://previous/"));
    assert_eq!(state.retained.as_ref().unwrap().first, 7);
    assert_eq!(state.retained.as_ref().unwrap().second, "ready");
    assert!(state.updates.is_empty());
}

#[test]
fn writes_to_closed_pages_are_ignored() {
    let mut app = App::new();
    app.add_plugins(UiStatePlugin::<SnapshotState>::default());
    let entity = app.world_mut().spawn_empty().id();
    app.world_mut().despawn(entity);

    app.world_mut()
        .trigger(UiStateWrite::<SnapshotState>::from_event(
            entity,
            &SnapshotState { value: 7 },
        ));
    app.update();

    assert!(app.world().get_entity(entity).is_err());
}

#[test]
fn delivery_only_targets_pages_with_the_requested_ui_state() {
    let mut app = App::new();
    let file = app
        .world_mut()
        .spawn(UiState::<FileUiState>::default())
        .id();
    let direct = app.world_mut().spawn_empty().id();
    app.insert_resource(Targets { file, direct })
        .init_resource::<Delivered>()
        .add_observer(record_write)
        .add_systems(Update, deliver);

    app.update();

    let delivered = app.world().resource::<Delivered>();
    assert_eq!(delivered.writes, vec![file]);
}
