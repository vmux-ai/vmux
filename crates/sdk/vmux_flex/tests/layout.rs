use bevy_math::Vec2;
use golden::{GOLDEN, MUTATION_GOLDEN};
use harness::{Harness, TARGETS};
use vmux_flex::ComputedNode as FlexComputed;

#[path = "layout/golden.rs"]
mod golden;
#[path = "layout/harness.rs"]
mod harness;

#[test]
fn the_mutation_script_matches_the_frozen_tables() {
    let steps = Harness::mutation_script();
    assert_eq!(
        steps.len(),
        MUTATION_GOLDEN.len(),
        "the script changed length; regenerate with emit_golden_tables"
    );
    for (step, golden) in steps.iter().zip(MUTATION_GOLDEN) {
        assert_eq!(step.label, golden.step, "steps drifted out of order");
        assert_eq!(
            step.rows.len(),
            golden.rows.len(),
            "{}: the tree changed shape",
            golden.step
        );
        for (row, frozen) in step.rows.iter().zip(golden.rows) {
            assert_eq!(row.0, frozen.0, "{}: labels drifted", golden.step);
            assert_eq!(
                row.1,
                Vec2::new(frozen.1, frozen.2),
                "{} / {}: size",
                golden.step,
                row.0
            );
            assert_eq!(
                row.2,
                Vec2::new(frozen.3, frozen.4),
                "{} / {}: centre",
                golden.step,
                row.0
            );
        }
    }
}

#[test]
fn the_frozen_tables_span_every_target() {
    for (size, scale) in TARGETS {
        assert!(
            GOLDEN
                .iter()
                .any(|golden| golden.size == *size && golden.scale == *scale),
            "no frozen tree at {}x{} @{scale}",
            size.x,
            size.y
        );
    }
}

#[test]
fn geometry_matches_the_frozen_tables() {
    for golden in GOLDEN {
        let harness = Harness::start(&golden.spec(), golden.size, golden.scale);
        assert_eq!(
            harness.nodes.len(),
            golden.rows.len(),
            "{}: the tree changed shape; regenerate with emit_golden_tables",
            golden.case
        );
        for (node, row) in harness.nodes.iter().zip(golden.rows) {
            let computed = harness
                .app
                .world()
                .get::<FlexComputed>(node.entity)
                .expect("computed");
            assert_eq!(node.label, row.0, "{}: labels drifted", golden.case);
            assert_eq!(
                computed.size,
                Vec2::new(row.1, row.2),
                "{} / {}: size",
                golden.case,
                node.label
            );
            assert_eq!(
                computed.center,
                Vec2::new(row.3, row.4),
                "{} / {}: centre",
                golden.case,
                node.label
            );
        }
    }
}
