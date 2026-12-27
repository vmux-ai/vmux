use std::fs;

use vmux_test::{
    GoldenDiffPlugin, GoldenDiffReport, GoldenError, GoldenImageCheck, GoldenImageDiffOutcome,
    GoldenImageDiffRequest, GoldenMode, GoldenTextCheck, GoldenTextDiff, GoldenTextDiffOutcome,
    GoldenTextDiffRequest, GoldenTolerance, RgbaImage, TempDirEnvironment, TempDirPlugin, TestApp,
};

fn solid_rgba(width: u32, height: u32, pixel: [u8; 4]) -> RgbaImage {
    let count = (width as usize) * (height as usize);
    let mut pixels = Vec::with_capacity(count * 4);
    for _ in 0..count {
        pixels.extend_from_slice(&pixel);
    }
    RgbaImage {
        width,
        height,
        pixels,
    }
}

#[test]
fn rgba_golden_diff_checks_exact_match_tolerance_dimensions_and_diff_pixels() {
    let base = solid_rgba(2, 2, [90, 120, 150, 255]);
    let strict = GoldenTolerance {
        max_channel_delta: 0,
        max_mismatch_ratio: 0.0,
    };

    let exact = GoldenDiffReport::try_from((&base, &base, strict)).unwrap();
    assert!(exact.passed);
    assert_eq!(exact.width, 2);
    assert_eq!(exact.height, 2);
    assert_eq!(exact.total_pixels, 4);
    assert_eq!(exact.mismatched_pixels, 0);
    assert_eq!(exact.max_channel_delta, 0);
    assert_eq!(exact.mismatch_ratio, 0.0);
    assert_eq!(&exact.diff_pixels[0..4], &[30, 40, 50, 255]);

    let mut nudged = base.clone();
    nudged.pixels[0] = 94;
    let channel_tol = GoldenTolerance {
        max_channel_delta: 4,
        max_mismatch_ratio: 0.0,
    };
    let within_channel = GoldenDiffReport::try_from((&nudged, &base, channel_tol)).unwrap();
    assert!(within_channel.passed);
    assert_eq!(within_channel.mismatched_pixels, 0);
    assert_eq!(within_channel.max_channel_delta, 4);

    let failed_strict = GoldenDiffReport::try_from((&nudged, &base, strict)).unwrap();
    assert!(!failed_strict.passed);
    assert_eq!(failed_strict.mismatched_pixels, 1);
    assert_eq!(failed_strict.max_channel_delta, 4);
    assert!((failed_strict.mismatch_ratio - 0.25).abs() < 1e-12);
    assert_eq!(&failed_strict.diff_pixels[0..4], &[255, 0, 0, 255]);
    assert_eq!(&failed_strict.diff_pixels[4..8], &[30, 40, 50, 255]);

    let ratio_pass = GoldenDiffReport::try_from((
        &nudged,
        &base,
        GoldenTolerance {
            max_channel_delta: 0,
            max_mismatch_ratio: 0.25,
        },
    ))
    .unwrap();
    assert!(ratio_pass.passed);

    let ratio_fail = GoldenDiffReport::try_from((
        &nudged,
        &base,
        GoldenTolerance {
            max_channel_delta: 0,
            max_mismatch_ratio: 0.20,
        },
    ))
    .unwrap();
    assert!(!ratio_fail.passed);

    let wrong_size = solid_rgba(3, 2, [90, 120, 150, 255]);
    assert_eq!(
        GoldenDiffReport::try_from((&wrong_size, &base, strict)).unwrap_err(),
        GoldenError::DimensionMismatch {
            actual_width: 3,
            actual_height: 2,
            expected_width: 2,
            expected_height: 2,
        }
    );

    let truncated = RgbaImage {
        width: 2,
        height: 2,
        pixels: vec![0; 12],
    };
    assert_eq!(
        GoldenDiffReport::try_from((&truncated, &base, strict)).unwrap_err(),
        GoldenError::InvalidPixelBuffer {
            width: 2,
            height: 2,
            expected_bytes: 16,
            actual_bytes: 12,
        }
    );
}

#[test]
fn file_backed_image_and_text_goldens_support_verify_and_update_modes() {
    let harness = TestApp::new(3_000).with_plugin(TempDirPlugin::new("vmux-golden"));
    let dir = harness.assert_resource::<TempDirEnvironment>();
    let image_path = dir.join("snapshots/button.rgba");
    let text_path = dir.join("snapshots/card.ron");
    let expected = solid_rgba(2, 2, [12, 34, 56, 255]);
    let strict = GoldenTolerance::default();

    assert_eq!(
        GoldenImageCheck::try_from((image_path.as_path(), &expected, strict, GoldenMode::Verify))
            .unwrap_err(),
        GoldenError::MissingGolden {
            path: image_path.clone(),
        }
    );

    let updated =
        GoldenImageCheck::try_from((image_path.as_path(), &expected, strict, GoldenMode::Update))
            .unwrap();
    assert!(updated.updated);
    assert!(updated.report.passed);
    assert!(image_path.is_file());

    let verified =
        GoldenImageCheck::try_from((image_path.as_path(), &expected, strict, GoldenMode::Verify))
            .unwrap();
    assert!(!verified.updated);
    assert!(verified.report.passed);

    let mut changed = expected.clone();
    changed.pixels[4] = 200;
    let mismatch =
        GoldenImageCheck::try_from((image_path.as_path(), &changed, strict, GoldenMode::Verify))
            .unwrap_err();
    assert!(matches!(
        mismatch,
        GoldenError::ImageMismatch { ref report, .. } if report.mismatched_pixels == 1
    ));

    let corrupt_path = dir.join("snapshots/corrupt.rgba");
    fs::write(&corrupt_path, b"NOTRGBA").unwrap();
    let corrupt = GoldenImageCheck::try_from((
        corrupt_path.as_path(),
        &expected,
        strict,
        GoldenMode::Verify,
    ))
    .unwrap_err();
    assert!(matches!(corrupt, GoldenError::InvalidGoldenFile { .. }));

    let expected_ron = "(\n    title: \"Vmux\",\n    count: 1,\n    status: \"ok\",\n)\n";
    assert_eq!(
        GoldenTextCheck::try_from((text_path.as_path(), expected_ron, GoldenMode::Verify))
            .unwrap_err(),
        GoldenError::MissingGolden {
            path: text_path.clone(),
        }
    );
    let text_updated =
        GoldenTextCheck::try_from((text_path.as_path(), expected_ron, GoldenMode::Update)).unwrap();
    assert!(text_updated.updated);
    assert!(text_updated.diff.passed);

    let text_verified =
        GoldenTextCheck::try_from((text_path.as_path(), expected_ron, GoldenMode::Verify)).unwrap();
    assert!(!text_verified.updated);
    assert!(text_verified.diff.passed);

    let altered_ron = "(\n    title: \"Vmux\",\n    count: 2,\n    status: \"ok\",\n)\n";
    let text_error =
        GoldenTextCheck::try_from((text_path.as_path(), altered_ron, GoldenMode::Verify))
            .unwrap_err();
    match text_error {
        GoldenError::TextMismatch { diff, .. } => {
            assert!(!diff.passed);
            assert_eq!(diff.changed_lines, 2);
            assert!(diff.unified_diff.contains("--- expected"));
            assert!(diff.unified_diff.contains("+++ actual"));
            assert!(diff.unified_diff.contains("-    count: 1,"));
            assert!(diff.unified_diff.contains("+    count: 2,"));
            assert!(diff.unified_diff.contains("     title: \"Vmux\","));
        }
        other => panic!("expected TextMismatch, got {other:?}"),
    }
}

#[test]
fn golden_diff_plugin_evaluates_image_and_text_requests_in_ecs() {
    let mut harness = TestApp::new(4_000)
        .with_plugin(GoldenDiffPlugin)
        .with_plugin(GoldenDiffPlugin);
    assert_eq!(GoldenMode::default(), GoldenMode::Verify);

    let image_target = harness.world_mut().spawn_empty().id();
    let text_target = harness.world_mut().spawn_empty().id();
    let frame = solid_rgba(2, 1, [10, 20, 30, 255]);

    harness.send(GoldenImageDiffRequest {
        target: image_target,
        actual: frame.clone(),
        expected: frame,
        tolerance: GoldenTolerance::default(),
    });
    harness.send(GoldenTextDiffRequest {
        target: text_target,
        actual: "line 1\nline 2\nline 3\n".to_string(),
        expected: "line 1\nline two\nline 3\n".to_string(),
    });

    let image_outcome = harness
        .world()
        .get::<GoldenImageDiffOutcome>(image_target)
        .expect("image diff outcome");
    assert!(image_outcome.report.as_ref().expect("passed report").passed);

    let text_outcome = harness
        .world()
        .get::<GoldenTextDiffOutcome>(text_target)
        .expect("text diff outcome");
    assert!(!text_outcome.report.passed);
    assert_eq!(text_outcome.report.changed_lines, 2);
    assert_eq!(
        GoldenTextDiff::from(("same", "same")),
        GoldenTextDiff {
            passed: true,
            unified_diff: String::new(),
            changed_lines: 0,
        }
    );
}
