use super::*;
use attachments::{ApplyHydratedAttachments, ApplySelectedAttachments};
use base64::Engine;
use hydration::{HydratedTranscript, HydrationPaths};

#[test]
fn video_paths_in_user_text_hydrate_without_modifying_the_prompt() {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_ecs::time::TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ChatMediaPlugin,
    ));
    let original = r"inspect /tmp/Screen\ Recording.mov";
    let webview = app
        .world_mut()
        .spawn((
            SessionView,
            crate::host::ChatTranscriptProjection::default(),
            crate::host::ChatSnapshotProjection::default(),
            crate::host::prompt::ChatPromptFocusRevision::default(),
        ))
        .id();
    app.world_mut()
        .get_mut::<crate::host::ChatTranscriptProjection>(webview)
        .unwrap()
        .state
        .items
        .push(ChatItem::User {
            event_id: String::new(),
            text: original.into(),
            context: None,
            attachments: Vec::new(),
            created_at_ms: 0,
        });
    let paths = {
        let mut transcript = app
            .world()
            .get::<crate::host::ChatTranscriptProjection>(webview)
            .unwrap()
            .state
            .clone();
        let snapshot = app
            .world()
            .get::<crate::host::ChatSnapshotProjection>(webview)
            .unwrap()
            .0
            .clone();
        let projection = app
            .world()
            .get::<ChatAttachmentProjection>(webview)
            .unwrap();
        assert!(HydratedTranscript::from((projection, &mut transcript)).0);
        let paths = Vec::from(HydrationPaths(projection, &transcript, &snapshot));
        app.world_mut()
            .get_mut::<crate::host::ChatTranscriptProjection>(webview)
            .unwrap()
            .state = transcript;
        paths
    };
    assert_eq!(paths, vec!["/tmp/Screen Recording.mov"]);
    app.world_mut().trigger(ApplyHydratedAttachments {
        webview,
        paths: paths.clone(),
        attachments: vec![ChatAttachment {
            path: paths[0].clone(),
            mime_type: "video/mp4".into(),
            media_url: "http://127.0.0.1:12345/video".into(),
            ..Default::default()
        }],
        videos: Default::default(),
    });
    app.world_mut().flush();
    let transcript = &app
        .world()
        .get::<crate::host::ChatTranscriptProjection>(webview)
        .unwrap()
        .state;
    let ChatItem::User {
        text, attachments, ..
    } = &transcript.items[0]
    else {
        panic!();
    };
    assert_eq!(text, original);
    assert_eq!(attachments[0].media_url, "http://127.0.0.1:12345/video");
    let projection = app
        .world()
        .get::<ChatAttachmentProjection>(webview)
        .unwrap();
    let snapshot = &app
        .world()
        .get::<crate::host::ChatSnapshotProjection>(webview)
        .unwrap()
        .0;
    assert!(Vec::from(HydrationPaths(projection, transcript, snapshot)).is_empty());
}

#[test]
fn media_projection_rejects_stale_results() {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_ecs::time::TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ChatMediaPlugin,
    ));
    let webview = app.world_mut().spawn(SessionView).id();
    app.world_mut().trigger(ChatMediaQuery {
        webview,
        query: Some("old".into()),
    });
    app.world_mut().flush();
    let stale = app
        .world()
        .get::<ChatMediaProjection>(webview)
        .unwrap()
        .0
        .request_id;
    app.world_mut()
        .get_mut::<ChatMediaProjection>(webview)
        .unwrap()
        .0
        .entries
        .push(ChatMediaEntry {
            path: "/repo/old.rs".into(),
            name: "old.rs".into(),
            ..Default::default()
        });
    app.world_mut().trigger(ChatMediaQuery {
        webview,
        query: Some("new".into()),
    });
    app.world_mut().flush();
    let current = app
        .world()
        .get::<ChatMediaProjection>(webview)
        .unwrap()
        .0
        .request_id;
    assert_eq!(
        app.world()
            .get::<ChatMediaProjection>(webview)
            .unwrap()
            .0
            .entries[0]
            .name,
        "old.rs"
    );
    assert!(
        !app.world()
            .get::<ChatMediaProjection>(webview)
            .unwrap()
            .0
            .loading
    );
    app.world_mut().spawn((
        ChatMediaListTask { webview },
        ChatMediaListOutcome(ChatMediaEntries {
            request_id: stale,
            query: "old".into(),
            entries: Vec::new(),
        }),
    ));
    app.update();
    assert_eq!(
        app.world()
            .get::<ChatMediaProjection>(webview)
            .unwrap()
            .0
            .entries[0]
            .name,
        "old.rs"
    );
    app.world_mut().spawn((
        ChatMediaListTask { webview },
        ChatMediaListOutcome(ChatMediaEntries {
            request_id: current,
            query: "new".into(),
            entries: Vec::new(),
        }),
    ));
    app.update();
    assert!(
        app.world()
            .get::<ChatMediaProjection>(webview)
            .unwrap()
            .0
            .entries
            .is_empty()
    );
    assert!(
        !app.world()
            .get::<ChatMediaProjection>(webview)
            .unwrap()
            .0
            .loading
    );
}

#[test]
fn project_file_query_lists_source_files_for_bare_and_typed_mentions() {
    let root =
        std::env::temp_dir().join(format!("vmux-composer-file-query-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(root.join("docs")).unwrap();
    std::fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
    std::fs::write(root.join("docs/readme.md"), "docs").unwrap();

    let all = ChatMediaEntries::from(ComposerFileQuery {
        request_id: 1,
        root: root.clone(),
        query: String::new(),
    });
    assert!(all.entries.iter().any(|entry| entry.name == "main.rs"));
    assert!(all.entries.iter().any(|entry| entry.name == "readme.md"));

    let matched = ChatMediaEntries::from(ComposerFileQuery {
        request_id: 2,
        root: root.clone(),
        query: "main".to_string(),
    });
    assert_eq!(matched.entries[0].name, "main.rs");
    assert_eq!(matched.entries[0].parent, "src");
    assert_eq!(matched.entries[0].display_path(), "src/main.rs");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn closing_the_file_selector_clears_its_projection() {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_ecs::time::TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ChatMediaPlugin,
    ));
    let webview = app.world_mut().spawn(SessionView).id();
    app.world_mut().trigger(ChatMediaQuery {
        webview,
        query: Some(String::new()),
    });
    app.world_mut().flush();
    app.world_mut()
        .get_mut::<ChatMediaProjection>(webview)
        .unwrap()
        .0
        .entries
        .push(ChatMediaEntry {
            path: "/repo/a.rs".into(),
            name: "a.rs".into(),
            ..Default::default()
        });

    app.world_mut().trigger(ChatMediaQuery {
        webview,
        query: None,
    });
    app.world_mut().flush();
    let projection = &app.world().get::<ChatMediaProjection>(webview).unwrap().0;
    assert!(!projection.loading);
    assert!(projection.query.is_empty());
    assert!(projection.entries.is_empty());
}

#[test]
fn attachment_projection_deduplicates_requests_and_hydrates_every_surface() {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_ecs::time::TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ChatMediaPlugin,
    ));
    let image = ChatAttachment {
        path: "/tmp/image.png".into(),
        name: "image.png".into(),
        mime_type: "image/png".into(),
        size: 4,
        preview_data_url: String::new(),
        media_url: String::new(),
    };
    let webview = app
        .world_mut()
        .spawn((
            SessionView,
            crate::host::ChatTranscriptProjection::default(),
            crate::host::ChatSnapshotProjection::default(),
            crate::host::prompt::ChatPromptFocusRevision::default(),
        ))
        .id();
    app.world_mut()
        .get_mut::<crate::host::ChatTranscriptProjection>(webview)
        .unwrap()
        .state
        .items
        .push(ChatItem::User {
            event_id: String::new(),
            text: "inspect".into(),
            context: None,
            attachments: vec![image.clone()],
            created_at_ms: 0,
        });
    app.world_mut()
        .get_mut::<crate::host::ChatSnapshotProjection>(webview)
        .unwrap()
        .0
        .queued
        .push(vmux_session::event::QueuedPromptSnapshot {
            id: 1,
            text: String::new(),
            attachments: vec![image.clone()],
        });
    app.world_mut().trigger(ApplySelectedAttachments {
        webview,
        attachments: vec![image.clone(), image.clone()],
        videos: Default::default(),
    });
    app.world_mut().flush();
    assert_eq!(
        app.world()
            .get::<ChatAttachmentProjection>(webview)
            .unwrap()
            .selected
            .len(),
        1
    );
    assert!(
        app.world()
            .get::<ChatAttachmentProjection>(webview)
            .unwrap()
            .pending
            .contains("/tmp/image.png")
    );

    let preview = ChatAttachment {
        preview_data_url: "data:image/png;base64,cG5n".into(),
        ..image
    };
    app.world_mut().trigger(ApplyHydratedAttachments {
        webview,
        paths: vec!["/tmp/image.png".into()],
        attachments: vec![preview.clone()],
        videos: Default::default(),
    });
    app.world_mut().flush();
    let projection = app
        .world()
        .get::<ChatAttachmentProjection>(webview)
        .unwrap();
    let transcript = &app
        .world()
        .get::<crate::host::ChatTranscriptProjection>(webview)
        .unwrap()
        .state;
    let snapshot = &app
        .world()
        .get::<crate::host::ChatSnapshotProjection>(webview)
        .unwrap()
        .0;
    assert_eq!(
        projection.selected[0].preview_data_url,
        preview.preview_data_url
    );
    let ChatItem::User { attachments, .. } = &transcript.items[0] else {
        panic!("expected user item");
    };
    assert_eq!(attachments[0].preview_data_url, preview.preview_data_url);
    assert_eq!(
        snapshot.queued[0].attachments[0].preview_data_url,
        preview.preview_data_url
    );
    assert!(Vec::from(HydrationPaths(projection, transcript, snapshot)).is_empty());
}

#[test]
fn attachment_projection_removes_selected_paths() {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_ecs::time::TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ChatMediaPlugin,
    ));
    let webview = app
        .world_mut()
        .spawn((
            SessionView,
            crate::host::ChatTranscriptProjection::default(),
            crate::host::ChatSnapshotProjection::default(),
            crate::host::prompt::ChatPromptFocusRevision::default(),
        ))
        .id();
    app.world_mut().trigger(ApplySelectedAttachments {
        webview,
        attachments: vec![ChatAttachment {
            path: "/tmp/image.png".into(),
            ..Default::default()
        }],
        videos: Default::default(),
    });
    app.world_mut().flush();
    assert_eq!(
        app.world()
            .get::<ChatAttachmentProjection>(webview)
            .unwrap()
            .selected
            .len(),
        1
    );
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: webview,
        payload: crate::event::ChatRemoveAttachment {
            path: "/tmp/image.png".into(),
        },
    });
    app.world_mut().flush();
    assert!(
        app.world()
            .get::<ChatAttachmentProjection>(webview)
            .unwrap()
            .selected
            .is_empty()
    );
}

#[test]
fn media_query_paths_decode_percent_escapes() {
    let root = std::env::temp_dir().join(format!(
        "vmux-composer-percent-query-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(root.join("Pictures")).unwrap();
    std::fs::write(root.join("Pictures/My Image%.png"), "png").unwrap();

    let matched = ChatMediaEntries::from(ComposerFileQuery {
        request_id: 1,
        root: root.clone(),
        query: "Pictures/My%20Image%25.png".to_string(),
    });
    assert_eq!(matched.entries.len(), 1);
    assert_eq!(matched.entries[0].name, "My Image%.png");
    assert_eq!(matched.entries[0].parent, "Pictures");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn media_thumbnail_is_small_png_data_url() {
    let path =
        std::env::temp_dir().join(format!("vmux-media-thumbnail-{}.png", uuid::Uuid::new_v4()));
    let image = image::RgbaImage::from_pixel(2048, 1024, image::Rgba([20, 40, 60, 255]));
    image.save(&path).unwrap();
    let source_size = std::fs::metadata(&path).unwrap().len();

    let data_url = AttachmentMedia(&path).thumbnail_data_url(source_size);

    std::fs::remove_file(path).unwrap();
    let encoded = data_url.strip_prefix("data:image/png;base64,").unwrap();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .unwrap();
    let thumbnail = image::load_from_memory(&bytes).unwrap();
    assert_eq!(
        thumbnail.width().max(thumbnail.height()),
        crate::MediaThumbnail::MAX_EDGE,
        "a preview is bounded by the edge the composer and the transcript draw it at"
    );
}

#[test]
fn clipboard_tiff_is_converted_to_png() {
    let image = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        4,
        3,
        image::Rgba([20, 40, 60, 255]),
    ));
    let mut tiff = std::io::Cursor::new(Vec::new());
    image.write_to(&mut tiff, image::ImageFormat::Tiff).unwrap();

    let png = Vec::try_from(ClipboardTiff(&tiff.into_inner())).unwrap();
    let decoded = image::load_from_memory_with_format(&png, image::ImageFormat::Png).unwrap();

    assert_eq!((decoded.width(), decoded.height()), (4, 3));
}
