use std::io::Write;

use crate::crx::ChromeExtensionId;
use base64::Engine;
use vmux_job::Job;

use super::package::{DownloadedInstall, InstallOutput, PackageInstaller, Staging};
use super::*;

impl PackageInstaller {
    fn fixture_crx(manifest: &str) -> (String, Vec<u8>) {
        let public_key = b"PUBKEY";
        let id = ChromeExtensionId::from_public_key(public_key).into_string();
        let mut zip_bytes = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut zip_bytes));
            zip.start_file("manifest.json", zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(manifest.as_bytes()).unwrap();
            zip.start_file("background.js", zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"chrome.runtime.onInstalled.addListener(() => {});")
                .unwrap();
            zip.finish().unwrap();
        }
        let header = [0x12u8, 0x08, 0x0a, 0x06, b'P', b'U', b'B', b'K', b'E', b'Y'];
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"Cr24");
        bytes.extend_from_slice(&3u32.to_le_bytes());
        bytes.extend_from_slice(&(header.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&header);
        bytes.extend_from_slice(&zip_bytes);
        (id, bytes)
    }
}

#[test]
fn crx_unpack_stages_verified_source_without_changing_the_installed_package_or_index() {
    let root = tempfile::tempdir().unwrap();
    let (fixture_id, fixture_bytes) = PackageInstaller::fixture_crx(
        r#"{"manifest_version":3,"name":"Fixture","version":"1.0","background":{"service_worker":"background.js"}}"#,
    );
    let store = store::ExtensionStore::at(root.path());
    let installed = store.source_dir(&fixture_id, "1.0");
    std::fs::create_dir_all(&installed).unwrap();
    std::fs::write(installed.join("background.js"), "previous").unwrap();
    let output = PackageInstaller {
        id: fixture_id.clone(),
        profile: "test".into(),
        staging: Staging::new(root.path().join("staging/operation")),
    }
    .unpack(fixture_bytes)
    .unwrap();
    assert!(output.source.join("manifest.json").exists());
    assert_eq!(
        std::fs::read_to_string(installed.join("background.js")).unwrap(),
        "previous"
    );
    let failed = root.path().join("staging/failed");
    std::fs::create_dir_all(&failed).unwrap();
    std::fs::write(failed.join("download.crx"), "invalid archive").unwrap();
    let result = PackageInstaller {
        id: fixture_id,
        profile: "test".into(),
        staging: Staging::new(failed.clone()),
    }
    .unpack(Vec::new());
    assert!(result.is_err());
    Staging::await_removal(&failed);
    assert!(!failed.exists());
    assert!(!root.path().join("index.json").exists());
    assert_eq!(
        output.entry.source_hash,
        store.source_hash(&output.source).unwrap()
    );
    assert_eq!(
        output.entry.public_key_b64,
        Some(base64::engine::general_purpose::STANDARD.encode(b"PUBKEY"))
    );
    assert!(!output.entry.enabled_for("test"));
    let staged = output.staging.path().to_path_buf();
    drop(output);
    Staging::await_removal(&staged);
    assert!(!staged.exists());
    assert_eq!(
        std::fs::read_to_string(installed.join("background.js")).unwrap(),
        "previous"
    );
}

#[test]
fn unpack_refuses_download_from_a_replaced_install_context() {
    let directory = tempfile::tempdir().unwrap();
    let (fixture_id, fixture_bytes) =
        PackageInstaller::fixture_crx(r#"{"name":"Example","version":"1","manifest_version":3}"#);
    let crx_path = directory.path().join("download.crx");
    std::fs::write(&crx_path, &fixture_bytes).unwrap();
    let staged = directory.path().join("staging/request");
    std::fs::create_dir_all(&staged).unwrap();
    let mut app = App::new();
    app.add_plugins(crate::CorePlugin);
    let root = app
        .world_mut()
        .spawn((
            crate::Root(directory.path().to_path_buf()),
            crate::Seed(Ok(store::Index::default())),
        ))
        .id();
    app.update();
    let ticket = app
        .world()
        .get::<crate::core::Scope>(root)
        .unwrap()
        .0
        .clone();
    let job = UnpackJob {
        downloaded: DownloadedInstall {
            id: fixture_id.clone(),
            profile: "previous-profile".into(),
            staging: Staging::new(staged.clone()),
            crx_path: crx_path.clone(),
        },
        request: InstallRequest {
            ticket,
            profile: "current-profile".into(),
            id: fixture_id,
        },
    };
    assert!(job.run().is_err());
    assert!(!staged.join("unpacked").exists());
    assert_eq!(std::fs::read(crx_path).unwrap(), fixture_bytes);
    assert!(
        crate::filesystem::FileStore::read(directory.path())
            .unwrap()
            .entries
            .is_empty()
    );
}

#[test]
fn requester_completion_waits_for_materialization_and_the_core_metadata_commit() {
    let directory = tempfile::tempdir().unwrap();
    let staged = directory.path().join("staging/success");
    std::fs::create_dir_all(&staged).unwrap();
    std::fs::write(staged.join("download.crx"), "download").unwrap();
    let mut app = App::new();
    app.add_plugins((crate::CorePlugin, InstallPlugin))
        .add_message::<MaterializeRequest>()
        .add_message::<MaterializeCompleted>();
    let root = app
        .world_mut()
        .spawn((
            Binding,
            crate::Root("/extensions".into()),
            crate::Seed(Ok(store::Index::default())),
        ))
        .id();
    app.world_mut().spawn(ExtensionCatalog::default());
    app.update();
    let mut catalog = bevy::ecs::system::SystemState::<Catalog>::new(app.world_mut());
    let ticket = catalog
        .get(app.world())
        .unwrap()
        .ticket(root)
        .unwrap()
        .clone();
    let requester = app.world_mut().spawn_empty().id();
    let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let entry = store::ExtEntry {
        id: id.into(),
        name: "Example".into(),
        version: "1".into(),
        ..Default::default()
    };
    let operation = app
        .world_mut()
        .spawn((
            Operation::bundle("extension.install").unwrap().running(),
            ExtensionInstallOperation,
            ExtensionInstallRequest {
                source: id.into(),
                requester: Some(requester),
            },
            InstallRequest {
                ticket: ticket.clone(),
                profile: "personal".into(),
                id: id.into(),
            },
            JobResult::<UnpackJob>(Ok(Ok(InstallOutput {
                entry: entry.clone(),
                source: staged.join("unpacked"),
                staging: Staging::new(staged.clone()),
            }))),
        ))
        .id();
    app.update();
    let materialize = app
        .world_mut()
        .resource_mut::<Messages<MaterializeRequest>>()
        .drain()
        .next()
        .unwrap();
    assert_eq!(materialize.operation, operation);
    assert!(
        app.world_mut()
            .resource_mut::<Messages<ExtensionInstallCompleted>>()
            .drain()
            .next()
            .is_none()
    );
    app.world_mut().write_message(MaterializeCompleted {
        ticket: ticket.clone(),
        operation,
        result: Ok(entry),
    });
    app.update();
    app.update();
    let write = app
        .world_mut()
        .resource_mut::<Messages<crate::WriteTaskRequest>>()
        .drain()
        .next()
        .unwrap();
    assert_eq!(write.operation, operation);
    assert!(
        app.world_mut()
            .resource_mut::<Messages<ExtensionInstallCompleted>>()
            .drain()
            .next()
            .is_none()
    );
    app.world_mut().write_message(crate::WriteCompleted {
        ticket: ticket.clone(),
        operation,
        revision: write.revision,
        result: Ok(()),
    });
    app.update();
    let completed = app
        .world_mut()
        .resource_mut::<Messages<ExtensionInstallCompleted>>()
        .drain()
        .next()
        .unwrap();
    assert_eq!(completed.requester, requester);
    assert_eq!(completed.id, id);
    assert!(completed.success);
    assert_eq!(
        app.world().get::<OperationState>(operation),
        Some(&OperationState::Succeeded)
    );
    assert!(
        app.world()
            .get::<ExtensionInstallRequest>(operation)
            .is_none()
    );
    assert!(app.world().get::<InstallOwner>(operation).is_none());
    drop(materialize);
    Staging::await_removal(&staged);
    assert!(!staged.exists());
    let canceled_staging = directory.path().join("staging/canceled");
    std::fs::create_dir_all(&canceled_staging).unwrap();
    std::fs::write(canceled_staging.join("download.crx"), "download").unwrap();
    let canceled = app
        .world_mut()
        .spawn((
            Operation::bundle("extension.install").unwrap().running(),
            ExtensionInstallOperation,
            ExtensionInstallRequest {
                source: id.into(),
                requester: None,
            },
            InstallRequest {
                ticket,
                profile: "personal".into(),
                id: id.into(),
            },
            JobResult::<UnpackJob>(Ok(Ok(InstallOutput {
                entry: store::ExtEntry {
                    id: id.into(),
                    name: "Example".into(),
                    version: "2".into(),
                    ..Default::default()
                },
                source: canceled_staging.join("unpacked"),
                staging: Staging::new(canceled_staging.clone()),
            }))),
        ))
        .id();
    app.update();
    let worker = app
        .world_mut()
        .resource_mut::<Messages<MaterializeRequest>>()
        .drain()
        .next()
        .unwrap();
    app.world_mut()
        .entity_mut(canceled)
        .insert(OperationState::Canceled);
    app.update();
    assert!(canceled_staging.join("download.crx").exists());
    drop(worker);
    Staging::await_removal(&canceled_staging);
    assert!(!canceled_staging.exists());
}
