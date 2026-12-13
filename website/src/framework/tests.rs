use crate::mdx::MdxBlock;

use super::{FRAMEWORK_DOCS, sections, tracks};

const COMPILED_MDX_EXAMPLES: &[(&str, &[&str])] = &[
    (
        "ecs-architecture",
        &[
            include_str!("../../../examples/tests/sdk_docs/ecs_composition.rs"),
            include_str!("../../../examples/tests/sdk_docs/ecs_system_param.rs"),
        ],
    ),
    (
        "host",
        &[include_str!(
            "../../../examples/tests/sdk_docs/portable_host.rs"
        )],
    ),
    (
        "plugins",
        &[
            include_str!("../../../examples/tests/sdk_docs/plugins_composition.rs"),
            include_str!("../../../examples/tests/sdk_docs/query_cache.rs"),
        ],
    ),
    (
        "state-and-events",
        &[include_str!(
            "../../../examples/tests/sdk_docs/state_and_events_host.rs"
        )],
    ),
    (
        "extend-vmux",
        &[include_str!(
            "../../../examples/tests/sdk_docs/extend_plugin.rs"
        )],
    ),
    (
        "testing",
        &[include_str!(
            "../../../examples/tests/sdk_docs/headless_test.rs"
        )],
    ),
];

#[test]
fn all_framework_mdx_sections_parse_and_render_blocks() {
    assert_eq!(FRAMEWORK_DOCS.len(), 12);
    for section in FRAMEWORK_DOCS.iter() {
        assert!(!section.slug.is_empty());
        let nav_key = format!("fw-nav-{}", section.slug);
        assert!(
            !crate::i18n::Locale::EnUs.lookup(&nav_key).is_empty(),
            "missing sidebar/section heading key {nav_key}"
        );
        assert!(
            !section.doc.blocks.is_empty(),
            "{} has empty MDX body",
            section.slug
        );
    }
}

#[test]
fn every_framework_rust_example_matches_compiled_sdk_docs_source() {
    for section in FRAMEWORK_DOCS.iter() {
        let rust_blocks: Vec<&str> = section
            .doc
            .blocks
            .iter()
            .filter_map(|block| match block {
                MdxBlock::CodeFence { lang, code, .. } if lang == "rust" => Some(code.as_str()),
                _ => None,
            })
            .collect();
        let expected = COMPILED_MDX_EXAMPLES
            .iter()
            .find(|(slug, _)| *slug == section.slug.as_str())
            .map(|(_, list)| *list)
            .unwrap_or(&[]);
        assert_eq!(
            rust_blocks.len(),
            expected.len(),
            "framework section `{}` has {} Rust blocks but {} compiled examples mapped",
            section.slug,
            rust_blocks.len(),
            expected.len()
        );
        for (idx, (actual, compiled)) in rust_blocks.iter().zip(expected.iter()).enumerate() {
            assert_eq!(
                actual.trim(),
                compiled.trim(),
                "framework/{} Rust block #{} drifted from its compiled examples/tests/sdk_docs file",
                section.slug,
                idx + 1
            );
        }
    }
    for (label, code) in [
        ("tracks::RUST_QS_MAIN", tracks::RUST_QS_MAIN),
        ("tracks::RUST_QS_COUNTER", tracks::RUST_QS_COUNTER),
        ("tracks::RUST_QS_VIEW", tracks::RUST_QS_VIEW),
        ("tracks::JS_QS_HOST", tracks::JS_QS_HOST),
        ("tracks::HOST_UI_DIOXUS", tracks::HOST_UI_DIOXUS),
        (
            "sections::SHARED_EXAMPLE_CORE",
            sections::SHARED_EXAMPLE_CORE,
        ),
    ] {
        assert!(
            !code.trim().is_empty(),
            "{label} must reference a non-empty compiled sdk_docs file"
        );
    }
}
