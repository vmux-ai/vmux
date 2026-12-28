#![cfg(feature = "contracts")]

use std::fmt::Debug;

use bevy_app::{App, Update};
use bevy_ecs::prelude::{
    IntoScheduleConfigs, Local, Message, MessageReader, MessageWriter, ResMut, Resource,
};
use rkyv::api::high::{HighDeserializer, HighSerializer, HighValidator};
use rkyv::bytecheck::CheckBytes;
use rkyv::rancor::Error as RkyvError;
use rkyv::ser::allocator::ArenaHandle;
use rkyv::util::AlignedVec;
use vmux_api::UiEvent;
use vmux_ecs::CollectionView;
use vmux_project::contract::{
    ProjectActionMenuRequest, ProjectArchiveRequest, ProjectCloneRequest,
    ProjectCollectionViewRequest, ProjectCreateRequest, ProjectDeleteConfirmRequest,
    ProjectDeleteRequest, ProjectEntry, ProjectFolderPickRequest, ProjectFormCloseRequest,
    ProjectFormNameRequest, ProjectFormOpenRequest, ProjectFormRepositoryRequest,
    ProjectFormSourceRequest, ProjectImportRequest, ProjectSaveRequest, ProjectSessionsViewRequest,
    ProjectSource, ProjectSourceKind,
};
use vmux_project::{ProjectId, ProjectPlugin};

#[derive(Resource)]
struct Received<M>(Vec<M>);

fn emit_once<M: Message + Clone>(payload: M) -> impl FnMut(MessageWriter<M>, Local<bool>) {
    move |mut writer: MessageWriter<M>, mut sent: Local<bool>| {
        if !*sent {
            *sent = true;
            writer.write(payload.clone());
        }
    }
}

fn collect<M: Message + Clone>(mut reader: MessageReader<M>, mut received: ResMut<Received<M>>) {
    for message in reader.read() {
        received.0.push(message.clone());
    }
}

fn assert_headless_message_round_trip<M>(payload: M)
where
    M: Message + Clone + PartialEq + Debug,
{
    let mut app = App::new();
    app.add_plugins(ProjectPlugin)
        .insert_resource(Received::<M>(Vec::new()))
        .add_systems(Update, (emit_once(payload.clone()), collect::<M>).chain());
    app.update();
    assert_eq!(app.world().resource::<Received<M>>().0, vec![payload]);
}

fn assert_wire_contract<M>(value: &M, expected_id: &str, expected_name: &str, expected_perm: &str)
where
    M: UiEvent
        + PartialEq
        + Debug
        + rkyv::Archive
        + for<'a> rkyv::Serialize<HighSerializer<AlignedVec, ArenaHandle<'a>, RkyvError>>,
    M::Archived: rkyv::Deserialize<M, HighDeserializer<RkyvError>>
        + for<'a> CheckBytes<HighValidator<'a, RkyvError>>,
{
    assert_eq!(M::ID, expected_id);
    assert_eq!(M::id(), expected_id);
    assert_eq!(M::NAME, expected_name);
    assert_eq!(M::PERMISSION, expected_perm);
    assert_eq!(M::VERSION, 1);
    let bytes = rkyv::to_bytes::<RkyvError>(value).expect("serialize project message");
    let decoded = rkyv::from_bytes::<M, RkyvError>(&bytes).expect("deserialize project message");
    assert_eq!(&decoded, value);
}

#[test]
fn project_requests_deliver_headlessly_via_message_writer_without_ui_runtime() {
    assert_headless_message_round_trip(ProjectCreateRequest {
        name: "demo".into(),
    });
    assert_headless_message_round_trip(ProjectImportRequest);
    assert_headless_message_round_trip(ProjectCloneRequest {
        repository: "vmux-ai/vmux".into(),
    });
    assert_headless_message_round_trip(ProjectArchiveRequest {
        url: "app://projects/demo".into(),
        archived: true,
    });
    assert_headless_message_round_trip(ProjectDeleteRequest {
        url: "app://projects/demo".into(),
    });
    assert_headless_message_round_trip(ProjectCollectionViewRequest {
        view: CollectionView::Grid,
    });
    assert_headless_message_round_trip(ProjectFormOpenRequest {
        project: Some(ProjectEntry {
            id: ProjectId("app://projects/demo".into()),
            name: "demo".into(),
            ..Default::default()
        }),
    });
    assert_headless_message_round_trip(ProjectFormCloseRequest);
    assert_headless_message_round_trip(ProjectFormNameRequest {
        name: "renamed".into(),
    });
    assert_headless_message_round_trip(ProjectFormSourceRequest {
        source: ProjectSourceKind::Github,
    });
    assert_headless_message_round_trip(ProjectFormRepositoryRequest {
        repository: "vmux-ai/vmux".into(),
    });
    assert_headless_message_round_trip(ProjectActionMenuRequest {
        url: Some("app://projects/demo".into()),
    });
    assert_headless_message_round_trip(ProjectDeleteConfirmRequest {
        url: Some("app://projects/demo".into()),
    });
    assert_headless_message_round_trip(ProjectSessionsViewRequest {
        view: CollectionView::List,
    });
    assert_headless_message_round_trip(ProjectSaveRequest {
        request_id: "req-1".into(),
        project: Some(ProjectId("app://projects/demo".into())),
        revision: 3,
        name: "demo".into(),
        source: ProjectSource::Local("/tmp/demo".into()),
    });
    assert_headless_message_round_trip(ProjectFolderPickRequest {
        request_id: "req-2".into(),
        directory: "/tmp/demo".into(),
    });
}

#[test]
fn project_requests_preserve_ui_event_wire_ids_permissions_and_rkyv_codec() {
    assert_wire_contract(
        &ProjectCreateRequest {
            name: "demo".into(),
        },
        "project_create@1",
        "project_create",
        "ProjectCreateRequest",
    );
    assert_wire_contract(
        &ProjectImportRequest,
        "project_import@1",
        "project_import",
        "ProjectImportRequest",
    );
    assert_wire_contract(
        &ProjectCloneRequest {
            repository: "vmux-ai/vmux".into(),
        },
        "project_clone@1",
        "project_clone",
        "ProjectCloneRequest",
    );
    assert_wire_contract(
        &ProjectArchiveRequest {
            url: "app://projects/demo".into(),
            archived: true,
        },
        "project_archive@1",
        "project_archive",
        "ProjectArchiveRequest",
    );
    assert_wire_contract(
        &ProjectDeleteRequest {
            url: "app://projects/demo".into(),
        },
        "project_delete@1",
        "project_delete",
        "ProjectDeleteRequest",
    );
    assert_wire_contract(
        &ProjectCollectionViewRequest {
            view: CollectionView::Grid,
        },
        "project_collection_view@1",
        "project_collection_view",
        "ProjectCollectionViewRequest",
    );
    assert_wire_contract(
        &ProjectFormOpenRequest { project: None },
        "project_form_open@1",
        "project_form_open",
        "ProjectFormOpenRequest",
    );
    assert_wire_contract(
        &ProjectFormCloseRequest,
        "project_form_close@1",
        "project_form_close",
        "ProjectFormCloseRequest",
    );
    assert_wire_contract(
        &ProjectFormNameRequest {
            name: "demo".into(),
        },
        "project_form_name@1",
        "project_form_name",
        "ProjectFormNameRequest",
    );
    assert_wire_contract(
        &ProjectFormSourceRequest {
            source: ProjectSourceKind::Local,
        },
        "project_form_source@1",
        "project_form_source",
        "ProjectFormSourceRequest",
    );
    assert_wire_contract(
        &ProjectFormRepositoryRequest {
            repository: "vmux-ai/vmux".into(),
        },
        "project_form_repository@1",
        "project_form_repository",
        "ProjectFormRepositoryRequest",
    );
    assert_wire_contract(
        &ProjectActionMenuRequest { url: None },
        "project_action_menu@1",
        "project_action_menu",
        "ProjectActionMenuRequest",
    );
    assert_wire_contract(
        &ProjectDeleteConfirmRequest { url: None },
        "project_delete_confirm@1",
        "project_delete_confirm",
        "ProjectDeleteConfirmRequest",
    );
    assert_wire_contract(
        &ProjectSessionsViewRequest {
            view: CollectionView::List,
        },
        "project_sessions_view@1",
        "project_sessions_view",
        "ProjectSessionsViewRequest",
    );
    assert_wire_contract(
        &ProjectSaveRequest {
            request_id: "req-1".into(),
            project: None,
            revision: 0,
            name: "demo".into(),
            source: ProjectSource::New,
        },
        "project_save@1",
        "project_save",
        "ProjectSaveRequest",
    );
    assert_wire_contract(
        &ProjectFolderPickRequest {
            request_id: "req-2".into(),
            directory: "/tmp/demo".into(),
        },
        "project_folder_pick@1",
        "project_folder_pick",
        "ProjectFolderPickRequest",
    );
}
