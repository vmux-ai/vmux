use super::*;

#[test]
fn fragment_changes_keep_the_retained_page_snapshot() {
    let mut cache = UiStateCache::<SnapshotState>::default();
    let mut metadata = crate::PageMetadata {
        url: "git://repository#diff-first".to_string(),
        ..Default::default()
    };
    let mut state = UiState::<SnapshotState>::default();
    state.replace(
        UiStateCache::<SnapshotState>::key(&metadata),
        Some(SnapshotState { value: 42 }),
    );
    metadata.url = "git://repository#diff-second".to_string();
    state.bind(UiStateCache::<SnapshotState>::key(&metadata), &mut cache);
    assert_eq!(state.current(), Some(&SnapshotState { value: 42 }));
}

#[test]
fn cold_file_navigation_keeps_the_old_document_until_content_and_preserves_the_editor_theme() {
    let mut app = App::new();
    app.add_plugins(UiStatePlugin::<FileUiState>::default())
        .init_resource::<Emitted>()
        .add_observer(record_file_state);
    let entity = app
        .world_mut()
        .spawn((
            UiState::<FileUiState>::default(),
            crate::PageMetadata {
                url: "file:///first.rs".to_string(),
                ..Default::default()
            },
        ))
        .id();
    let mut browsers = Browsers::default();
    browsers.set_externally_hosted(entity);
    app.world_mut().insert_non_send(browsers);
    ReadyPage::authorize::<FileUiState>(&mut app, entity, "file:///first.rs");
    ReadyPage::allow::<FileUiState>(&mut app, "file:///second.rs");
    let meta = |path: &str, revision| FileMetaEvent {
        revision,
        path: path.to_string(),
        abs_path: path.to_string(),
        kind: FileDocumentKind::Text,
        language: "Rust".to_string(),
        total_lines: 1,
        indent: Default::default(),
        line_ending: Default::default(),
        encoding: Default::default(),
    };
    let viewport = || FileViewportPatch {
        first_row: 0,
        total_rows: 1,
        total_lines: 1,
        wrap_columns: 0,
        layouts: Vec::new(),
        lines: Vec::new(),
        sticky: Vec::new(),
    };
    app.world_mut()
        .trigger(UiStateWrite::<FileUiState>::from_event(
            entity,
            &FileUiStatePatch {
                meta: Some(meta("/first.rs", 1)),
                viewport: Some(viewport()),
                theme: Some(FileThemeEvent {
                    font_family: "Mono".to_string(),
                    font_size: 12.0,
                    line_height: 1.0,
                }),
                ..Default::default()
            },
        ));
    app.update();
    assert_eq!(app.world().resource::<Emitted>().frames.len(), 1);
    app.world_mut()
        .get_mut::<crate::PageMetadata>(entity)
        .unwrap()
        .url = "file:///second.rs".to_string();
    app.world_mut()
        .trigger(UiStateWrite::<FileUiState>::from_event(
            entity,
            &FileDirtyEvent { dirty: false },
        ));
    app.update();
    let emitted = app.world().resource::<Emitted>();
    assert_eq!(emitted.frames.len(), 1);
    assert_eq!(
        emitted.state.document.meta.as_ref().unwrap().abs_path,
        "/first.rs"
    );
    app.world_mut()
        .trigger(UiStateWrite::<FileUiState>::from_event(
            entity,
            &FileUiStatePatch {
                meta: Some(meta("/second.rs", 2)),
                viewport: Some(viewport()),
                ..Default::default()
            },
        ));
    app.update();
    let emitted = app.world().resource::<Emitted>();
    assert_eq!(emitted.frames.len(), 2);
    assert_eq!(
        emitted.state.document.meta.as_ref().unwrap().abs_path,
        "/second.rs"
    );
    assert_eq!(
        emitted.state.document.theme.as_ref().unwrap().font_family,
        "Mono"
    );
}

#[derive(Resource, Default)]
struct PresentedValue(u32);

fn present_snapshot(emitted: Res<SnapshotEmitted>, mut presented: ResMut<PresentedValue>) {
    presented.0 = emitted.state.value;
}

#[test]
fn early_state_flush_delivers_before_presentation_in_the_same_frame() {
    let mut app = App::new();
    app.add_plugins(UiStatePlugin::<SnapshotState>::with_post_update_flush())
        .init_resource::<SnapshotEmitted>()
        .init_resource::<PresentedValue>()
        .add_observer(record_snapshot)
        .add_systems(PostUpdate, present_snapshot.after(UiStateFlushSet));
    let entity = app
        .world_mut()
        .spawn(UiState::<SnapshotState>::default())
        .id();
    let mut browsers = Browsers::default();
    browsers.set_externally_hosted(entity);
    app.world_mut().insert_non_send(browsers);
    ReadyPage::authorize::<SnapshotState>(&mut app, entity, "vmux://snapshot/");
    app.world_mut()
        .trigger(UiStateWrite::<SnapshotState>::from_event(
            entity,
            &SnapshotState { value: 42 },
        ));
    app.update();
    assert_eq!(app.world().resource::<PresentedValue>().0, 42);
    assert_eq!(app.world().resource::<SnapshotEmitted>().frames.len(), 1);
}

#[test]
fn same_frame_updates_emit_one_snapshot() {
    let mut app = App::new();
    app.add_plugins(UiStatePlugin::<FileUiState>::default())
        .init_resource::<Emitted>()
        .add_observer(record_file_state);
    let entity = app
        .world_mut()
        .spawn(UiState::<FileUiState>::default())
        .id();
    let mut browsers = Browsers::default();
    browsers.set_externally_hosted(entity);
    app.world_mut().insert_non_send(browsers);
    ReadyPage::authorize::<FileUiState>(&mut app, entity, "vmux://file/");

    app.world_mut()
        .trigger(UiStateWrite::<FileUiState>::from_event(
            entity,
            &FileDirtyEvent { dirty: true },
        ));
    app.world_mut()
        .trigger(UiStateWrite::<FileUiState>::from_event(
            entity,
            &FileDirtyEvent { dirty: false },
        ));
    app.update();

    let emitted = app.world().resource::<Emitted>();
    assert_eq!(emitted.frames.len(), 1);
    assert!(matches!(emitted.frames[0], UiStateFrame::Snapshot(_)));
    assert!(!emitted.state.document.dirty.as_ref().unwrap().dirty);
}

#[test]
fn snapshot_updates_retry_and_replay_the_latest_value() {
    let mut app = App::new();
    app.add_plugins(UiStatePlugin::<SnapshotState>::default())
        .init_resource::<SnapshotEmitted>()
        .add_observer(record_snapshot);
    let entity = app
        .world_mut()
        .spawn(crate::PageMetadata {
            url: "vmux://snapshot/".to_string(),
            ..Default::default()
        })
        .id();

    app.world_mut()
        .trigger(UiStateWrite::<SnapshotState>::from_event(
            entity,
            &SnapshotState { value: 7 },
        ));
    app.update();
    assert!(app.world().resource::<SnapshotEmitted>().frames.is_empty());

    let mut browsers = Browsers::default();
    browsers.set_externally_hosted(entity);
    app.world_mut().insert_non_send(browsers);
    ReadyPage::authorize::<SnapshotState>(&mut app, entity, "vmux://snapshot/");
    app.update();

    app.world_mut().trigger(UiInput {
        webview: entity,
        payload: vmux_api::PageReady {},
    });
    app.update();

    let emitted = app.world().resource::<SnapshotEmitted>();
    assert_eq!(emitted.frames.len(), 2);
    assert_eq!(emitted.state.value, 7);
}

#[test]
fn activation_does_not_replay_an_already_synced_snapshot() {
    let mut app = App::new();
    app.add_plugins(UiStatePlugin::<SnapshotState>::default())
        .init_resource::<SnapshotEmitted>()
        .add_observer(record_snapshot);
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
    app.update();

    app.world_mut()
        .trigger(crate::page::PageActivated::new(entity));
    app.update();

    let emitted = app.world().resource::<SnapshotEmitted>();
    assert_eq!(emitted.frames.len(), 1);
    assert_eq!(emitted.state.value, 7);
}

#[test]
fn a_reopened_route_receives_its_cached_snapshot() {
    let mut app = App::new();
    app.add_plugins(UiStatePlugin::<SnapshotState>::default())
        .init_resource::<SnapshotEmitted>()
        .add_observer(record_snapshot);
    let first = app
        .world_mut()
        .spawn(crate::PageMetadata {
            url: "vmux://cached/".into(),
            ..Default::default()
        })
        .id();
    let mut browsers = Browsers::default();
    browsers.set_externally_hosted(first);
    app.world_mut().insert_non_send(browsers);
    ReadyPage::authorize::<SnapshotState>(&mut app, first, "vmux://cached/");
    app.world_mut()
        .trigger(UiStateWrite::<SnapshotState>::from_event(
            first,
            &SnapshotState { value: 7 },
        ));
    app.update();
    app.world_mut().entity_mut(first).despawn();

    let reopened = app
        .world_mut()
        .spawn(crate::PageMetadata {
            url: "vmux://cached/".into(),
            ..Default::default()
        })
        .id();
    app.world_mut()
        .non_send_mut::<Browsers>()
        .set_externally_hosted(reopened);
    ReadyPage::authorize::<SnapshotState>(&mut app, reopened, "vmux://cached/");
    app.world_mut().trigger(UiInput {
        webview: reopened,
        payload: vmux_api::PageReady {},
    });
    app.update();
    app.update();

    let emitted = app.world().resource::<SnapshotEmitted>();
    assert_eq!(emitted.state.value, 7);
}

#[test]
fn closing_before_emit_caches_pending_updates() {
    let mut app = App::new();
    app.add_plugins(UiStatePlugin::<SnapshotState>::default())
        .init_resource::<SnapshotEmitted>()
        .add_observer(record_snapshot);
    let first = app
        .world_mut()
        .spawn((
            crate::PageMetadata {
                url: "vmux://pending-cache/".into(),
                ..Default::default()
            },
            UiState::<SnapshotState>::default(),
        ))
        .id();
    app.world_mut()
        .trigger(UiStateWrite::<SnapshotState>::from_event(
            first,
            &SnapshotState { value: 11 },
        ));
    app.world_mut().entity_mut(first).despawn();

    let reopened = app
        .world_mut()
        .spawn(crate::PageMetadata {
            url: "vmux://pending-cache/".into(),
            ..Default::default()
        })
        .id();
    let mut browsers = Browsers::default();
    browsers.set_externally_hosted(reopened);
    app.world_mut().insert_non_send(browsers);
    ReadyPage::authorize::<SnapshotState>(&mut app, reopened, "vmux://pending-cache/");
    app.world_mut().trigger(UiInput {
        webview: reopened,
        payload: vmux_api::PageReady {},
    });
    app.update();
    app.update();

    assert_eq!(app.world().resource::<SnapshotEmitted>().state.value, 11);
}

#[test]
fn transition_keeps_synced_state_across_activation() {
    let mut app = App::new();
    app.add_plugins(UiStatePlugin::<SnapshotState>::default())
        .init_resource::<SnapshotEmitted>()
        .add_observer(record_snapshot);
    let entity = app.world_mut().spawn(crate::PageTransition).id();
    let mut browsers = Browsers::default();
    browsers.set_externally_hosted(entity);
    app.world_mut().insert_non_send(browsers);
    ReadyPage::authorize::<SnapshotState>(&mut app, entity, "vmux://snapshot/");
    app.world_mut()
        .trigger(UiStateWrite::<SnapshotState>::from_event(
            entity,
            &SnapshotState { value: 7 },
        ));

    app.update();

    assert_eq!(app.world().resource::<SnapshotEmitted>().frames.len(), 1);

    app.world_mut()
        .entity_mut(entity)
        .remove::<crate::PageTransition>();
    app.world_mut()
        .trigger(crate::page::PageActivated::new(entity));
    app.update();

    let emitted = app.world().resource::<SnapshotEmitted>();
    assert_eq!(emitted.frames.len(), 1);
    assert_eq!(emitted.state.value, 7);
}

#[test]
fn blocked_page_retries_its_latest_snapshot_after_restore() {
    let mut app = App::new();
    app.add_plugins(UiStatePlugin::<SnapshotState>::default())
        .init_resource::<SnapshotEmitted>()
        .add_observer(record_snapshot);
    let entity = app.world_mut().spawn(BinIpcBlocked).id();
    let mut browsers = Browsers::default();
    browsers.set_externally_hosted(entity);
    app.world_mut().insert_non_send(browsers);
    ReadyPage::authorize::<SnapshotState>(&mut app, entity, "vmux://snapshot/");
    app.world_mut()
        .trigger(UiStateWrite::<SnapshotState>::from_event(
            entity,
            &SnapshotState { value: 7 },
        ));

    app.update();

    assert!(app.world().resource::<SnapshotEmitted>().frames.is_empty());

    app.world_mut().entity_mut(entity).remove::<BinIpcBlocked>();
    app.update();

    let emitted = app.world().resource::<SnapshotEmitted>();
    assert_eq!(emitted.frames.len(), 1);
    assert_eq!(emitted.state.value, 7);
}
