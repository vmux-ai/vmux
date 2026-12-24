use dioxus::prelude::*;

use crate::i18n::Locale;
use crate::mdx::MdxBlock;

use super::{ArchitectureGuide, SDK_DOCS, ShipWorkflowDiagram, depth, sections, tracks};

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
fn all_sdk_mdx_sections_parse_and_render_blocks() {
    assert_eq!(SDK_DOCS.len(), 13);
    for section in SDK_DOCS.iter() {
        assert!(!section.slug.is_empty());
        let nav_key = format!("fw-nav-{}", section.slug);
        assert!(
            !Locale::EnUs.lookup(&nav_key).is_empty(),
            "missing sidebar/section heading key {nav_key}"
        );
        assert!(
            !section.doc.blocks.is_empty(),
            "{} has empty MDX body",
            section.slug
        );
    }
    let extend_idx = SDK_DOCS
        .iter()
        .position(|doc| doc.slug == "extend-vmux")
        .expect("missing extend-vmux section");
    let ship_idx = SDK_DOCS
        .iter()
        .position(|doc| doc.slug == "ship-workflow")
        .expect("missing ship-workflow section");
    assert_eq!(ship_idx, extend_idx + 1);
    assert!(
        SDK_DOCS[ship_idx]
            .try_prompt
            .as_deref()
            .is_some_and(|prompt| prompt.contains("vmux-ship")),
        "ship-workflow frontmatter must include a vmux-ship try_prompt"
    );
}

#[component]
fn LocaleHarness(locale: Locale, child: Element) -> Element {
    use_context_provider(move || Signal::new(locale));
    child
}

fn render_with_locale<F: Fn() -> Element + 'static>(locale: Locale, render: F) -> String {
    let mut dom = VirtualDom::new_with_props(
        LocaleHarness,
        LocaleHarnessProps {
            locale,
            child: render(),
        },
    );
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn architecture_guide_renders_linear_single_column_sections_and_anchors() {
    let html = render_with_locale(Locale::EnUs, || rsx! { ArchitectureGuide {} });
    assert!(html.contains("data-arch-guide"));
    assert!(html.contains("data-arch-toc"));
    assert!(
        !html.contains("role=\"tablist\""),
        "ArchitectureGuide must not hide sections behind horizontal tabs"
    );
    assert!(
        !html.contains("role=\"tabpanel\""),
        "ArchitectureGuide must render all sections linearly instead of tabpanels"
    );
    for (id, section) in [
        ("arch-overview", "overview"),
        ("arch-app-dev", "app-dev"),
        ("arch-ecs-crates", "ecs-crates"),
        ("arch-specs-checks", "specs-checks"),
    ] {
        assert!(
            html.contains(&format!("href=\"#{id}\"")),
            "missing jump link #{id}"
        );
        assert!(
            html.contains(&format!("id=\"{id}\"")),
            "missing anchor id {id}"
        );
        assert!(
            html.contains(&format!("data-arch-section=\"{section}\"")),
            "missing linear section {section}"
        );
    }
    let overview_start = html.find("id=\"arch-overview\"").unwrap();
    let app_dev_start = html.find("id=\"arch-app-dev\"").unwrap();
    let ecs_start = html.find("id=\"arch-ecs-crates\"").unwrap();
    let specs_start = html.find("id=\"arch-specs-checks\"").unwrap();
    assert!(overview_start < app_dev_start);
    assert!(app_dev_start < ecs_start);
    assert!(ecs_start < specs_start);
    let overview_html = &html[overview_start..app_dev_start];
    let app_dev_html = &html[app_dev_start..ecs_start];
    let ecs_html = &html[ecs_start..specs_start];
    let specs_html = &html[specs_start..];
    assert!(
        overview_html.contains("Platform / Async Channels")
            && !overview_html.contains("External Drivers"),
        "Overview must render ArchitectureDiagram with current Pure ECS wording"
    );
    assert!(
        overview_html.contains("href=\"#ship-workflow\""),
        "Overview must link directly to #ship-workflow"
    );
    assert!(app_dev_html.contains("UiState") && app_dev_html.contains("UiEvent"));
    assert!(
        ecs_html.contains("<table")
            && ecs_html.contains("crates/sdk/*")
            && ecs_html.contains("crates/product/*")
            && ecs_html.contains("crates/product/app/*")
    );
    assert!(
        specs_html.contains("ecs-lint")
            && specs_html.contains("conventions")
            && specs_html.contains("policy")
            && specs_html.contains("demo-critic")
    );

    let ja_html = render_with_locale(Locale::Ja, || rsx! { ArchitectureGuide {} });
    assert!(ja_html.contains(Locale::Ja.lookup("fw-arch-toc-label")));
    assert!(ja_html.contains(Locale::Ja.lookup("fw-depth-l1-title")));
    assert_ne!(
        Locale::Ja.lookup("fw-depth-l1-title"),
        Locale::EnUs.lookup("fw-depth-l1-title")
    );
}

#[test]
fn ship_workflow_diagram_renders_linear_six_stages_and_try_in_vmux_prompt_link() {
    let html = render_with_locale(Locale::EnUs, || rsx! { ShipWorkflowDiagram {} });
    assert!(
        !html.contains("lg:grid-cols-3"),
        "ShipWorkflowDiagram must render linearly instead of a 3-column grid"
    );
    for (idx, num) in ["01", "02", "03", "04", "05", "06"].iter().enumerate() {
        assert!(
            html.contains(&format!("data-ship-stage=\"{num}\"")),
            "missing ship stage {num}"
        );
        assert!(
            html.contains(&format!("{}.", idx + 1)),
            "missing linear stage number {}.",
            idx + 1
        );
    }
    let expected_link = crate::site::run_prompt_deep_link(depth::SHIP_TRY_PROMPT);
    assert!(
        html.contains(&expected_link),
        "ShipWorkflowDiagram must render vmux-ship Try in Vmux deep link"
    );
    assert!(html.contains(Locale::EnUs.lookup("uc-try-in-vmux")));
}

#[test]
fn progressive_architecture_and_ship_keys_are_localized_in_all_15_locales() {
    assert_eq!(Locale::ALL.len(), 15);
    let required_keys = [
        "fw-arch-body",
        "fw-arch-toc-label",
        "fw-arch-col-layer",
        "fw-depth-label",
        "fw-depth-l1-tab",
        "fw-depth-l1-title",
        "fw-depth-l1-ship-cta",
        "fw-depth-l2-title",
        "fw-depth-l3-title",
        "fw-depth-l4-tab",
        "fw-depth-l4-title",
        "fw-nav-ship-workflow",
        "fw-ship-title",
        "fw-ship-body",
        "fw-ship-s1-body",
        "fw-ship-s6-body",
        "fw-ship-try-label",
    ];
    for locale in Locale::ALL {
        for key in required_keys {
            let val = locale.lookup(key);
            assert!(!val.is_empty(), "empty key {key} in {}", locale.code());
            if *locale != Locale::EnUs && key != "fw-nav-ship-workflow" {
                assert_ne!(
                    val,
                    Locale::EnUs.lookup(key),
                    "key {key} in {} fell back to English",
                    locale.code()
                );
            }
        }
    }
}

#[test]
fn every_sdk_rust_example_matches_compiled_sdk_docs_source() {
    for section in SDK_DOCS.iter() {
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
            "sdk section `{}` has {} Rust blocks but {} compiled examples mapped",
            section.slug,
            rust_blocks.len(),
            expected.len()
        );
        for (idx, (actual, compiled)) in rust_blocks.iter().zip(expected.iter()).enumerate() {
            assert_eq!(
                actual.trim(),
                compiled.trim(),
                "sdk/{} Rust block #{} drifted from its compiled examples/tests/sdk_docs file",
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

#[test]
fn sdk_js_ts_curated_example_renders_real_tsx_with_prehighlighted_tokens() {
    let js_example = sections::CURATED_EXAMPLES
        .iter()
        .find(|example| example.target == "JS/TS")
        .expect("missing JS/TS curated example");
    assert_eq!(js_example.lang, "tsx");
    assert_eq!(
        js_example.source_path,
        "packages/vmux-js/examples/react-vite/src/App.tsx"
    );
    assert!(js_example.code.contains("useUiState"));
    assert!(js_example.code.contains("useSendUiEvent"));
    assert!(!js_example.code.contains("fn main"));

    let prehighlighted =
        crate::markdown::lookup_prehighlighted(js_example.lang, js_example.code.trim_end())
            .expect("JS/TS App.tsx must be pre-highlighted at build time");
    assert!(
        prehighlighted.contains("syn-keyword")
            || prehighlighted.contains("syn-storage")
            || prehighlighted.contains("syn-string"),
        "App.tsx must contain syntax-colored spans: {prehighlighted}"
    );

    let html = render_with_locale(Locale::EnUs, || rsx! { super::ExamplesGrid {} });
    assert!(html.contains("packages/vmux-js/examples/react-vite/src/App.tsx"));
    assert!(html.contains("useUiState"));
    assert!(!html.contains("examples/apps/desktop/js_todo.rs"));
}

#[test]
fn every_sdk_static_code_block_is_prehighlighted_at_build_time() {
    assert!(
        crate::markdown::lookup_prehighlighted("rust", sections::SHARED_EXAMPLE_CORE.trim_end())
            .is_some(),
        "SHARED_EXAMPLE_CORE must be pre-highlighted"
    );
    for example in sections::CURATED_EXAMPLES {
        assert!(
            crate::markdown::lookup_prehighlighted(example.lang, example.code.trim_end()).is_some(),
            "curated example {} ({}) must be pre-highlighted",
            example.name,
            example.lang
        );
    }
    for section in SDK_DOCS.iter() {
        for block in &section.doc.blocks {
            if let MdxBlock::CodeFence { lang, code, .. } = block {
                assert!(
                    crate::markdown::lookup_prehighlighted(lang, code).is_some(),
                    "sdk/{} code fence ({lang}) must be pre-highlighted",
                    section.slug
                );
            }
        }
    }
}
