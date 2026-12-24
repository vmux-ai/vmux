use std::io::Write;
use std::sync::Arc;

use crate::catalog::ExtensionCatalog;
use crate::crx::ChromeExtensionId;
use base64::Engine;
use bevy::tasks::{IoTaskPool, TaskPool};
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};

use super::package::{DownloadedInstall, InstallOutput, PackageInstaller, StagingDirectory};
use super::*;

impl PackageInstaller {
    fn encode_varint(mut value: u64, out: &mut Vec<u8>) {
        loop {
            let mut byte = (value & 0x7f) as u8;
            value >>= 7;
            if value != 0 {
                byte |= 0x80;
            }
            out.push(byte);
            if value == 0 {
                break;
            }
        }
    }

    fn encode_bytes_field(field_number: u64, payload: &[u8], out: &mut Vec<u8>) {
        Self::encode_varint((field_number << 3) | 2, out);
        Self::encode_varint(payload.len() as u64, out);
        out.extend_from_slice(payload);
    }

    fn fixture_crx(manifest: &str) -> (String, Vec<u8>, Vec<u8>) {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).unwrap();
        let key_pair =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref(), &rng)
                .unwrap();
        let mut spki = vec![
            0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06,
            0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
        ];
        spki.extend_from_slice(key_pair.public_key().as_ref());
        let extension_id = ChromeExtensionId::from_public_key(&spki);
        let raw_id = <[u8; 16]>::from(&extension_id);
        let id = String::from(extension_id);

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

        let mut signed_header_data = Vec::new();
        Self::encode_bytes_field(1, &raw_id, &mut signed_header_data);

        let mut payload = Vec::new();
        payload.extend_from_slice(b"CRX3 SignedData\x00");
        payload.extend_from_slice(&(signed_header_data.len() as u32).to_le_bytes());
        payload.extend_from_slice(&signed_header_data);
        payload.extend_from_slice(&zip_bytes);
        let signature = key_pair.sign(&rng, &payload).unwrap();

        let mut proof = Vec::new();
        Self::encode_bytes_field(1, &spki, &mut proof);
        Self::encode_bytes_field(2, signature.as_ref(), &mut proof);

        let mut header = Vec::new();
        Self::encode_bytes_field(3, &proof, &mut header);
        Self::encode_bytes_field(10000, &signed_header_data, &mut header);

        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"Cr24");
        bytes.extend_from_slice(&3u32.to_le_bytes());
        bytes.extend_from_slice(&(header.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&header);
        bytes.extend_from_slice(&zip_bytes);
        (id, bytes, spki)
    }
}

fn test_staging(path: std::path::PathBuf) -> Arc<StagingDirectory> {
    IoTaskPool::get_or_init(TaskPool::new);
    Arc::new(StagingDirectory(path))
}

#[test]
fn crx_unpack_stages_verified_source_without_changing_the_installed_package_or_index() {
    let root = tempfile::tempdir().unwrap();
    let (fixture_id, fixture_bytes, fixture_spki) = PackageInstaller::fixture_crx(
        r#"{"manifest_version":3,"name":"Fixture","version":"1.0","background":{"service_worker":"background.js"}}"#,
    );
    let mut tampered = fixture_bytes.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 0xff;
    let tampered_dir = root.path().join("staging/tampered");
    assert!(
        PackageInstaller {
            id: fixture_id.clone(),
            profile: "test".into(),
            staging: test_staging(tampered_dir),
        }
        .unpack(tampered)
        .is_err()
    );
    let store = store::ExtensionStore::at(root.path());
    let installed = store.source_dir(&fixture_id, "1.0");
    std::fs::create_dir_all(&installed).unwrap();
    std::fs::write(installed.join("background.js"), "previous").unwrap();
    let output = PackageInstaller {
        id: fixture_id.clone(),
        profile: "test".into(),
        staging: test_staging(root.path().join("staging/operation")),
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
        staging: test_staging(failed.clone()),
    }
    .unpack(Vec::new());
    assert!(result.is_err());
    package::StagingDirectory::await_removal(&failed);
    assert!(!failed.exists());
    assert!(!root.path().join("index.json").exists());
    assert_eq!(
        output.entry.source_hash,
        store.source_hash(&output.source).unwrap()
    );
    assert_eq!(
        output.entry.public_key_b64,
        Some(base64::engine::general_purpose::STANDARD.encode(&fixture_spki))
    );
    assert!(!output.entry.enabled_for("test"));
    let staged = output.staging.0.clone();
    drop(output);
    package::StagingDirectory::await_removal(&staged);
    assert!(!staged.exists());
    assert_eq!(
        std::fs::read_to_string(installed.join("background.js")).unwrap(),
        "previous"
    );
}

#[test]
fn unpack_refuses_download_from_a_replaced_install_context() {
    let directory = tempfile::tempdir().unwrap();
    let (fixture_id, fixture_bytes, _) =
        PackageInstaller::fixture_crx(r#"{"name":"Example","version":"1","manifest_version":3}"#);
    let crx_path = directory.path().join("download.crx");
    std::fs::write(&crx_path, &fixture_bytes).unwrap();
    let staged = directory.path().join("staging/request");
    std::fs::create_dir_all(&staged).unwrap();
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        crate::CorePlugin,
        jobs::InstallJobsPlugin,
    ));
    app.world_mut().spawn((
        crate::Root(directory.path().to_path_buf()),
        crate::Seed(Ok(store::Index::default())),
    ));
    app.update();
    let entity = app
        .world_mut()
        .spawn((
            Operation::bundle("extension.install").unwrap().running(),
            PendingUnpack {
                downloaded: DownloadedInstall {
                    id: fixture_id.clone(),
                    profile: "previous-profile".into(),
                    staging: test_staging(staged.clone()),
                    crx_path: crx_path.clone(),
                },
                expected_id: fixture_id,
                expected_profile: "current-profile".into(),
            },
        ))
        .id();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        app.update();
        if let Some(outcome) = app.world().get::<UnpackOutcome>(entity) {
            assert!(outcome.0.is_err());
            break;
        }
        assert!(std::time::Instant::now() < deadline, "unpack timed out");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!staged.join("unpacked").exists());
    assert_eq!(std::fs::read(crx_path).unwrap(), fixture_bytes);
    assert!(
        crate::filesystem::FileStore(directory.path())
            .read()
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
    app.add_plugins((
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        crate::CorePlugin,
        InstallPlugin,
    ))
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
            UnpackOutcome(Ok(InstallOutput {
                entry: entry.clone(),
                source: staged.join("unpacked"),
                staging: test_staging(staged.clone()),
            })),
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
    package::StagingDirectory::await_removal(&staged);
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
            UnpackOutcome(Ok(InstallOutput {
                entry: store::ExtEntry {
                    id: id.into(),
                    name: "Example".into(),
                    version: "2".into(),
                    ..Default::default()
                },
                source: canceled_staging.join("unpacked"),
                staging: test_staging(canceled_staging.clone()),
            })),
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
    package::StagingDirectory::await_removal(&canceled_staging);
    assert!(!canceled_staging.exists());
}
