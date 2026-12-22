use std::collections::BTreeMap;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_update::{
    AvailableUpdate, CheckUpdateRequest, UpdateArtifact, UpdateArtifactVerified, UpdateAvailable,
    UpdateChannel, UpdateCheckFailed, UpdateConfig, UpdateManifest, UpdateManifestReceived,
    UpdatePhase, UpdatePlugin, UpdateSet, UpdateState, UpdateTarget, UpdateUpToDate,
    UpdateVerificationFailed, VerifyStagedArtifactRequest,
};

const MINISIGN_PUBLIC_KEY_B64: &str = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
const MINISIGN_PUBLIC_KEY_MULTILINE: &str = "untrusted comment: minisign public key E7620F1842B4E81F\nRWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
const MINISIGN_PREHASED_SIG_FOR_TEST: &str = "untrusted comment: signature from minisign secret key\nRUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=\ntrusted comment: timestamp:1556193335\tfile:test\ny/rUw2y8/hOUYjZU71eHp/Wo1KZ40fGy2VJEDl34XMJM+TX48Ss/17u3IvIfbVR1FkZZSNCisQbuQY+bHwhEBg==";
const MINISIGN_LEGACY_SIG_FOR_TEST: &str = "untrusted comment: signature from minisign secret key\nRWQf6LRCGA9i59SLOFxz6NxvASXDJeRtuZykwQepbDEGt87ig1BNpWaVWuNrm73YiIiJbq71Wi+dP9eKL8OC351vwIasSSbXxwA=\ntrusted comment: timestamp:1555779966\tfile:test\nQtKMXWyYcwdpZAlPF7tE2ENJkRd1ujvKjlj1m9RtHTBnZPa5WKU5uWRs5GoP5M/VqE81QFuMKI5k/SfNQUaOAA==";
const SHA256_TEST_LOWER: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";
const SHA256_CAPITAL_TEST_LOWER: &str =
    "532eaabd9574880dbf76b9b8cc00832c20a6ec113d682299550d7a6e0f345e25";

#[derive(Resource, Default)]
struct RecordedOutputs {
    available: Vec<AvailableUpdate>,
    observed_available: Vec<AvailableUpdate>,
    up_to_date: Vec<String>,
    check_failed: Vec<String>,
    verified: Vec<UpdateArtifactVerified>,
    observed_verified: Vec<UpdateArtifactVerified>,
    verify_failed: Vec<String>,
}

fn record_check_outputs(
    mut available: MessageReader<UpdateAvailable>,
    mut up_to_date: MessageReader<UpdateUpToDate>,
    mut out: ResMut<RecordedOutputs>,
) {
    for message in available.read() {
        out.available.push(message.update.clone());
    }
    for message in up_to_date.read() {
        out.up_to_date.push(message.current_version.clone());
    }
}

fn record_failures_and_verified(
    mut check_failed: MessageReader<UpdateCheckFailed>,
    mut verified: MessageReader<UpdateArtifactVerified>,
    mut out: ResMut<RecordedOutputs>,
) {
    for message in check_failed.read() {
        out.check_failed.push(message.error.clone());
    }
    for message in verified.read() {
        out.verified.push(message.clone());
    }
}

fn record_verify_failures(
    mut verify_failed: MessageReader<UpdateVerificationFailed>,
    mut out: ResMut<RecordedOutputs>,
) {
    for message in verify_failed.read() {
        out.verify_failed.push(message.reason.clone());
    }
}

fn on_available(trigger: On<UpdateAvailable>, mut out: ResMut<RecordedOutputs>) {
    out.observed_available.push(trigger.event().update.clone());
}

fn on_verified(trigger: On<UpdateArtifactVerified>, mut out: ResMut<RecordedOutputs>) {
    out.observed_verified.push(trigger.event().clone());
}

fn test_app(config: UpdateConfig) -> App {
    let mut app = App::new();
    app.add_plugins(UpdatePlugin)
        .insert_resource(config)
        .init_resource::<RecordedOutputs>()
        .add_observer(on_available)
        .add_observer(on_verified)
        .add_systems(
            Update,
            (
                record_check_outputs,
                record_failures_and_verified,
                record_verify_failures,
            )
                .after(UpdateSet::Verify),
        );
    app
}

fn default_config() -> UpdateConfig {
    UpdateConfig {
        current_version: "1.0.0".to_string(),
        channel: UpdateChannel::Stable,
        target: UpdateTarget {
            os: "macos".to_string(),
            arch: "aarch64".to_string(),
        },
        public_key: MINISIGN_PUBLIC_KEY_B64.to_string(),
        endpoint_url: "https://updates.example.com/manifest.json".to_string(),
    }
}

fn sample_artifact(url: &str) -> UpdateArtifact {
    UpdateArtifact {
        url: url.to_string(),
        sha256: SHA256_TEST_LOWER.to_string(),
        signature: MINISIGN_PREHASED_SIG_FOR_TEST.to_string(),
        size_bytes: 4,
    }
}

fn sample_manifest(
    version: &str,
    channel: UpdateChannel,
    target_key: &str,
    artifact: UpdateArtifact,
) -> UpdateManifest {
    let mut artifacts = BTreeMap::new();
    artifacts.insert(target_key.to_string(), artifact);
    UpdateManifest {
        version: version.to_string(),
        channel,
        notes: "Release highlights".to_string(),
        published_at: "2026-12-22T00:00:00Z".to_string(),
        artifacts,
    }
}

#[test]
fn default_target_reflects_compile_host_platform() {
    let target = UpdateTarget::default();
    assert_eq!(target.os, std::env::consts::OS);
    assert_eq!(target.arch, std::env::consts::ARCH);
    assert_eq!(
        target.to_string(),
        format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
    );
}

#[test]
fn check_request_transitions_to_checking_and_rejects_insecure_endpoint() {
    let mut app = test_app(default_config());
    app.world_mut().write_message(CheckUpdateRequest);
    app.update();

    let state = app.world().resource::<UpdateState>();
    assert_eq!(state.phase, UpdatePhase::Checking);
    assert_eq!(state.last_error, None);
    assert!(
        app.world()
            .resource::<RecordedOutputs>()
            .check_failed
            .is_empty()
    );

    let mut insecure_config = default_config();
    insecure_config.endpoint_url = "http://updates.example.com/manifest.json".to_string();
    let mut insecure_app = test_app(insecure_config);
    insecure_app.world_mut().write_message(CheckUpdateRequest);
    insecure_app.update();

    let state = insecure_app.world().resource::<UpdateState>();
    assert_eq!(state.phase, UpdatePhase::Failed);
    assert!(
        state
            .last_error
            .as_deref()
            .is_some_and(|msg| msg.contains("https://"))
    );
    assert_eq!(
        insecure_app
            .world()
            .resource::<RecordedOutputs>()
            .check_failed
            .len(),
        1
    );
}

#[test]
fn newer_semver_emits_available_message_and_observer_event() {
    let mut app = test_app(default_config());
    let artifact = sample_artifact("https://cdn.example.com/app-1.2.0-macos-aarch64.tar.gz");
    let manifest = sample_manifest(
        "1.2.0",
        UpdateChannel::Stable,
        "macos-aarch64",
        artifact.clone(),
    );

    let json = serde_json::to_vec(&manifest).expect("serialize manifest");
    let decoded = UpdateManifest::try_from(json.as_slice()).expect("decode manifest");
    assert_eq!(decoded, manifest);

    app.world_mut()
        .write_message(UpdateManifestReceived { manifest: decoded });
    app.update();

    let state = app.world().resource::<UpdateState>();
    assert_eq!(state.phase, UpdatePhase::Available);
    assert_eq!(state.total_bytes, 4);
    assert_eq!(state.last_error, None);
    let available = state.available.as_ref().expect("available update");
    assert_eq!(available.version, "1.2.0");
    assert_eq!(available.notes, "Release highlights");
    assert_eq!(available.artifact, artifact);

    let out = app.world().resource::<RecordedOutputs>();
    assert_eq!(out.available.len(), 1);
    assert_eq!(out.observed_available.len(), 1);
    assert_eq!(out.available[0].version, "1.2.0");
    assert_eq!(out.observed_available[0].version, "1.2.0");
    assert!(out.up_to_date.is_empty());
    assert!(out.check_failed.is_empty());
}

#[test]
fn equal_and_older_semver_emit_up_to_date_and_reject_downgrades() {
    for candidate in ["1.0.0", "0.9.9", "1.0.0-rc.1"] {
        let mut app = test_app(default_config());
        let manifest = sample_manifest(
            candidate,
            UpdateChannel::Stable,
            "macos-aarch64",
            sample_artifact("https://cdn.example.com/app.tar.gz"),
        );
        app.world_mut()
            .write_message(UpdateManifestReceived { manifest });
        app.update();

        let state = app.world().resource::<UpdateState>();
        assert_eq!(state.phase, UpdatePhase::UpToDate, "candidate={candidate}");
        assert_eq!(state.available, None, "candidate={candidate}");
        let out = app.world().resource::<RecordedOutputs>();
        assert!(out.available.is_empty(), "candidate={candidate}");
        assert!(out.check_failed.is_empty(), "candidate={candidate}");
        assert_eq!(
            out.up_to_date,
            vec!["1.0.0".to_string()],
            "candidate={candidate}"
        );
    }
}

#[test]
fn malformed_versions_missing_target_and_non_https_urls_emit_check_failed() {
    let mut bad_current = default_config();
    bad_current.current_version = "not-semver".to_string();
    let mut app = test_app(bad_current);
    app.world_mut().write_message(UpdateManifestReceived {
        manifest: sample_manifest(
            "1.2.0",
            UpdateChannel::Stable,
            "macos-aarch64",
            sample_artifact("https://cdn.example.com/app.tar.gz"),
        ),
    });
    app.update();
    assert_eq!(
        app.world().resource::<UpdateState>().phase,
        UpdatePhase::Failed
    );
    assert_eq!(
        app.world().resource::<RecordedOutputs>().check_failed.len(),
        1
    );

    let mut app = test_app(default_config());
    app.world_mut().write_message(UpdateManifestReceived {
        manifest: sample_manifest(
            "v1.2.0",
            UpdateChannel::Stable,
            "macos-aarch64",
            sample_artifact("https://cdn.example.com/app.tar.gz"),
        ),
    });
    app.update();
    assert_eq!(
        app.world().resource::<UpdateState>().phase,
        UpdatePhase::Failed
    );
    assert_eq!(
        app.world().resource::<RecordedOutputs>().check_failed.len(),
        1
    );

    let mut app = test_app(default_config());
    app.world_mut().write_message(UpdateManifestReceived {
        manifest: sample_manifest(
            "1.2.0",
            UpdateChannel::Stable,
            "linux-x86_64",
            sample_artifact("https://cdn.example.com/app.tar.gz"),
        ),
    });
    app.update();
    let state = app.world().resource::<UpdateState>();
    assert_eq!(state.phase, UpdatePhase::Failed);
    assert!(
        state
            .last_error
            .as_deref()
            .is_some_and(|msg| msg.contains("macos-aarch64"))
    );
    assert_eq!(
        app.world().resource::<RecordedOutputs>().check_failed.len(),
        1
    );

    for bad_url in [
        "http://cdn.example.com/app.tar.gz",
        "file:///tmp/app.tar.gz",
        "https://",
        "https://user@cdn.example.com/app.tar.gz",
        "https://cdn.example.com/app.tar.gz\n",
    ] {
        let mut app = test_app(default_config());
        app.world_mut().write_message(UpdateManifestReceived {
            manifest: sample_manifest(
                "1.2.0",
                UpdateChannel::Stable,
                "macos-aarch64",
                sample_artifact(bad_url),
            ),
        });
        app.update();
        assert_eq!(
            app.world().resource::<UpdateState>().phase,
            UpdatePhase::Failed,
            "url={bad_url}"
        );
        assert!(
            app.world()
                .resource::<RecordedOutputs>()
                .available
                .is_empty(),
            "url={bad_url}"
        );
        assert_eq!(
            app.world().resource::<RecordedOutputs>().check_failed.len(),
            1,
            "url={bad_url}"
        );
    }
}

#[test]
fn channel_filtering_blocks_mismatched_channels_and_accepts_matching_custom_channel() {
    for mismatched in [
        UpdateChannel::Beta,
        UpdateChannel::Canary,
        UpdateChannel::Custom("nightly".to_string()),
    ] {
        let mut app = test_app(default_config());
        app.world_mut().write_message(UpdateManifestReceived {
            manifest: sample_manifest(
                "2.0.0",
                mismatched.clone(),
                "macos-aarch64",
                sample_artifact("https://cdn.example.com/app.tar.gz"),
            ),
        });
        app.update();
        assert_eq!(
            app.world().resource::<UpdateState>().phase,
            UpdatePhase::UpToDate,
            "channel={mismatched:?}"
        );
        assert!(
            app.world()
                .resource::<RecordedOutputs>()
                .available
                .is_empty()
        );
        assert_eq!(
            app.world().resource::<RecordedOutputs>().up_to_date,
            vec!["1.0.0".to_string()]
        );
    }

    let mut custom_config = default_config();
    custom_config.channel = UpdateChannel::Custom("nightly".to_string());
    let mut app = test_app(custom_config);
    app.world_mut().write_message(UpdateManifestReceived {
        manifest: sample_manifest(
            "2.0.0-nightly.1",
            UpdateChannel::Custom("nightly".to_string()),
            "macos-aarch64",
            sample_artifact("https://cdn.example.com/nightly.tar.gz"),
        ),
    });
    app.update();
    assert_eq!(
        app.world().resource::<UpdateState>().phase,
        UpdatePhase::Available
    );
    assert_eq!(
        app.world().resource::<RecordedOutputs>().available[0].version,
        "2.0.0-nightly.1"
    );
}

#[test]
fn valid_sha256_and_minisign_signature_emit_verified_for_single_and_multiline_keys() {
    for key in [MINISIGN_PUBLIC_KEY_B64, MINISIGN_PUBLIC_KEY_MULTILINE] {
        let mut config = default_config();
        config.public_key = key.to_string();
        let mut app = test_app(config);
        app.world_mut().write_message(UpdateManifestReceived {
            manifest: sample_manifest(
                "1.2.0",
                UpdateChannel::Stable,
                "macos-aarch64",
                sample_artifact("https://cdn.example.com/app.tar.gz"),
            ),
        });
        app.update();

        app.world_mut().write_message(VerifyStagedArtifactRequest {
            payload: b"test".to_vec(),
            expected_sha256: SHA256_TEST_LOWER.to_string(),
            signature: MINISIGN_PREHASED_SIG_FOR_TEST.to_string(),
        });
        app.update();

        let state = app.world().resource::<UpdateState>();
        assert_eq!(state.phase, UpdatePhase::Verified);
        assert_eq!(state.last_error, None);

        let out = app.world().resource::<RecordedOutputs>();
        assert_eq!(out.verified.len(), 1);
        assert_eq!(out.observed_verified.len(), 1);
        assert_eq!(out.verified[0].version, "1.2.0");
        assert_eq!(out.verified[0].sha256, SHA256_TEST_LOWER);
        assert!(out.verify_failed.is_empty());
    }
}

#[test]
fn tampered_payload_bad_sha256_and_bad_or_legacy_signature_emit_verification_failed() {
    let cases = [
        (
            "tampered_payload_against_original_hash",
            SHA256_TEST_LOWER,
            b"Test".to_vec(),
            SHA256_TEST_LOWER.to_string(),
            MINISIGN_PREHASED_SIG_FOR_TEST.to_string(),
        ),
        (
            "tampered_payload_with_recomputed_hash_fails_minisign",
            SHA256_CAPITAL_TEST_LOWER,
            b"Test".to_vec(),
            SHA256_CAPITAL_TEST_LOWER.to_string(),
            MINISIGN_PREHASED_SIG_FOR_TEST.to_string(),
        ),
        (
            "uppercase_sha256_rejected",
            SHA256_TEST_LOWER,
            b"test".to_vec(),
            SHA256_TEST_LOWER.to_uppercase(),
            MINISIGN_PREHASED_SIG_FOR_TEST.to_string(),
        ),
        (
            "short_sha256_rejected",
            SHA256_TEST_LOWER,
            b"test".to_vec(),
            "9f86d081".to_string(),
            MINISIGN_PREHASED_SIG_FOR_TEST.to_string(),
        ),
        (
            "malformed_signature_rejected",
            SHA256_TEST_LOWER,
            b"test".to_vec(),
            SHA256_TEST_LOWER.to_string(),
            "not-a-valid-minisign-signature".to_string(),
        ),
        (
            "legacy_non_prehashed_signature_rejected",
            SHA256_TEST_LOWER,
            b"test".to_vec(),
            SHA256_TEST_LOWER.to_string(),
            MINISIGN_LEGACY_SIG_FOR_TEST.to_string(),
        ),
    ];

    for (label, manifest_sha256, payload, expected_sha256, signature) in cases {
        let mut app = test_app(default_config());
        let mut artifact = sample_artifact("https://cdn.example.com/app.tar.gz");
        artifact.sha256 = manifest_sha256.to_string();
        app.world_mut().write_message(UpdateManifestReceived {
            manifest: sample_manifest("1.2.0", UpdateChannel::Stable, "macos-aarch64", artifact),
        });
        app.update();

        app.world_mut().write_message(VerifyStagedArtifactRequest {
            payload,
            expected_sha256,
            signature,
        });
        app.update();

        let state = app.world().resource::<UpdateState>();
        assert_eq!(state.phase, UpdatePhase::Failed, "case={label}");
        assert!(state.last_error.is_some(), "case={label}");

        let out = app.world().resource::<RecordedOutputs>();
        assert!(out.verified.is_empty(), "case={label}");
        assert!(out.observed_verified.is_empty(), "case={label}");
        assert_eq!(out.verify_failed.len(), 1, "case={label}");
    }
}

#[test]
fn verification_requires_selected_update_and_rejects_artifact_substitution() {
    let mut no_selection_app = test_app(default_config());
    no_selection_app
        .world_mut()
        .write_message(VerifyStagedArtifactRequest {
            payload: b"test".to_vec(),
            expected_sha256: SHA256_TEST_LOWER.to_string(),
            signature: MINISIGN_PREHASED_SIG_FOR_TEST.to_string(),
        });
    no_selection_app.update();

    let state = no_selection_app.world().resource::<UpdateState>();
    assert_eq!(state.phase, UpdatePhase::Failed);
    assert!(
        state
            .last_error
            .as_deref()
            .is_some_and(|msg| msg.contains("selected"))
    );
    let out = no_selection_app.world().resource::<RecordedOutputs>();
    assert!(out.verified.is_empty());
    assert!(out.observed_verified.is_empty());
    assert_eq!(out.verify_failed.len(), 1);

    let mut substituted_app = test_app(default_config());
    let mut selected_artifact = sample_artifact("https://cdn.example.com/app-2.0.0.tar.gz");
    selected_artifact.sha256 = SHA256_CAPITAL_TEST_LOWER.to_string();
    substituted_app
        .world_mut()
        .write_message(UpdateManifestReceived {
            manifest: sample_manifest(
                "2.0.0",
                UpdateChannel::Stable,
                "macos-aarch64",
                selected_artifact,
            ),
        });
    substituted_app.update();

    substituted_app
        .world_mut()
        .write_message(VerifyStagedArtifactRequest {
            payload: b"test".to_vec(),
            expected_sha256: SHA256_TEST_LOWER.to_string(),
            signature: MINISIGN_PREHASED_SIG_FOR_TEST.to_string(),
        });
    substituted_app.update();

    let state = substituted_app.world().resource::<UpdateState>();
    assert_eq!(state.phase, UpdatePhase::Failed);
    assert!(
        state
            .last_error
            .as_deref()
            .is_some_and(|msg| msg.contains("2.0.0"))
    );
    let out = substituted_app.world().resource::<RecordedOutputs>();
    assert!(out.verified.is_empty());
    assert!(out.observed_verified.is_empty());
    assert_eq!(out.verify_failed.len(), 1);

    let mut matching_app = test_app(default_config());
    matching_app
        .world_mut()
        .write_message(UpdateManifestReceived {
            manifest: sample_manifest(
                "2.1.0",
                UpdateChannel::Stable,
                "macos-aarch64",
                sample_artifact("https://cdn.example.com/app-2.1.0.tar.gz"),
            ),
        });
    matching_app.update();

    matching_app
        .world_mut()
        .write_message(VerifyStagedArtifactRequest {
            payload: b"test".to_vec(),
            expected_sha256: SHA256_TEST_LOWER.to_string(),
            signature: MINISIGN_PREHASED_SIG_FOR_TEST.to_string(),
        });
    matching_app.update();

    let state = matching_app.world().resource::<UpdateState>();
    assert_eq!(state.phase, UpdatePhase::Verified);
    assert_eq!(state.last_error, None);
    let out = matching_app.world().resource::<RecordedOutputs>();
    assert_eq!(
        out.verified,
        vec![UpdateArtifactVerified {
            version: "2.1.0".to_string(),
            sha256: SHA256_TEST_LOWER.to_string(),
        }]
    );
    assert_eq!(out.observed_verified, out.verified);
    assert!(out.verify_failed.is_empty());
}
