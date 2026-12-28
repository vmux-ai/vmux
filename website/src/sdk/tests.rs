use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use dioxus::history::{History, MemoryHistory, provide_history_context};
use dioxus::prelude::*;
use dioxus_primitives::toast::ToastProvider;

use crate::Route;
use crate::i18n::{Locale, provide_locale};
use crate::lightbox::{LightboxModal, provide_lightbox};
use crate::markdown::lookup_prehighlighted;
use crate::mdx::MdxBlock;
use crate::site::{DeepLinkPromptToast, provide_deep_link_prompt, run_prompt_deep_link};

use super::catalog::{
    SdkCapabilityFilter, SdkCategory, SdkCrateEntry, all_crates, filter_crates, find_crate,
};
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
    let expected_link = run_prompt_deep_link(depth::SHIP_TRY_PROMPT);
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

    let prehighlighted = lookup_prehighlighted(js_example.lang, js_example.code.trim_end())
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
        lookup_prehighlighted("rust", sections::SHARED_EXAMPLE_CORE.trim_end()).is_some(),
        "SHARED_EXAMPLE_CORE must be pre-highlighted"
    );
    for example in sections::CURATED_EXAMPLES {
        assert!(
            lookup_prehighlighted(example.lang, example.code.trim_end()).is_some(),
            "curated example {} ({}) must be pre-highlighted",
            example.name,
            example.lang
        );
    }
    for section in SDK_DOCS.iter() {
        for block in &section.doc.blocks {
            if let MdxBlock::CodeFence { lang, code, .. } = block {
                assert!(
                    lookup_prehighlighted(lang, code).is_some(),
                    "sdk/{} code fence ({lang}) must be pre-highlighted",
                    section.slug
                );
            }
        }
    }
}

#[derive(Clone, PartialEq, Props)]
struct RouterHarnessProps {
    path: String,
}

#[component]
fn RouterHarness(props: RouterHarnessProps) -> Element {
    provide_history_context(
        Rc::new(MemoryHistory::with_initial_path(props.path.clone())) as Rc<dyn History>,
    );
    let _ = provide_locale();
    let _ = provide_lightbox();
    let _ = provide_deep_link_prompt();
    rsx! {
        ToastProvider {
            Router::<Route> {}
            LightboxModal {}
            DeepLinkPromptToast {}
        }
    }
}

fn render_router_path(path: &str) -> String {
    let mut dom = VirtualDom::new_with_props(
        RouterHarness,
        RouterHarnessProps {
            path: path.to_string(),
        },
    );
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

fn parse_vmux_toml_sdk_crates(raw: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut in_block = false;
    let mut name = String::new();
    let mut tier = String::new();
    let mut closure = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed == "[[publish.crates]]" {
            if in_block && tier == "sdk" && !name.is_empty() {
                out.push((name.clone(), closure));
            }
            in_block = true;
            name.clear();
            tier.clear();
            closure = false;
            continue;
        }
        if trimmed.starts_with('[') {
            if in_block && tier == "sdk" && !name.is_empty() {
                out.push((name.clone(), closure));
            }
            in_block = false;
            continue;
        }
        if !in_block {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let val = v.trim().trim_matches('"');
            match k.trim() {
                "name" => name = val.to_string(),
                "tier" => tier = val.to_string(),
                "in_sdk_closure" => closure = val == "true",
                _ => {}
            }
        }
    }
    if in_block && tier == "sdk" && !name.is_empty() {
        out.push((name, closure));
    }
    out
}

#[test]
fn sdk_catalog_covers_all_vmux_toml_sdk_crates_and_validates_dag() {
    let vmux_toml = include_str!("../../../vmux.toml");
    let expected = parse_vmux_toml_sdk_crates(vmux_toml);
    let crates = all_crates();
    assert_eq!(
        crates.len(),
        expected.len(),
        "catalog must index 100% of tier = \"sdk\" crates from vmux.toml"
    );

    let actual_pairs: Vec<(String, bool)> = crates
        .iter()
        .map(|c| (c.name.to_string(), c.in_sdk_closure))
        .collect();
    assert_eq!(
        actual_pairs, expected,
        "catalog must preserve vmux.toml topological order and in_sdk_closure flags"
    );

    for required in ["vmux_ecs", "vmux_db", "vmux_ui", "vmux_sdk", "vmux_git"] {
        assert!(find_crate(required).is_some(), "missing {required}");
    }

    let by_name: BTreeMap<&str, &SdkCrateEntry> = crates.iter().map(|c| (c.name, c)).collect();

    for entry in crates {
        assert!(
            !entry.description.is_empty(),
            "{} missing description",
            entry.name
        );
        assert_eq!(entry.license, "MIT OR Apache-2.0");

        let mut max_dep_depth = 0usize;
        for &dep in entry.depends_on {
            let dep_entry = by_name
                .get(dep)
                .unwrap_or_else(|| panic!("{} depends_on unknown SDK crate {dep}", entry.name));
            assert!(
                dep_entry.used_by.contains(&entry.name),
                "reverse edge missing: {dep}.used_by does not include {}",
                entry.name
            );
            max_dep_depth = max_dep_depth.max(dep_entry.sdk_depth);
        }
        let expected_depth = if entry.depends_on.is_empty() {
            0
        } else {
            max_dep_depth + 1
        };
        assert_eq!(
            entry.sdk_depth, expected_depth,
            "{} sdk_depth mismatch",
            entry.name
        );

        for &user in entry.used_by {
            let user_entry = by_name
                .get(user)
                .unwrap_or_else(|| panic!("{} used_by unknown SDK crate {user}", entry.name));
            assert!(
                user_entry.depends_on.contains(&entry.name),
                "forward edge missing: {user}.depends_on does not include {}",
                entry.name
            );
        }
    }

    let db = find_crate("vmux_db").expect("vmux_db");
    assert_eq!(db.sdk_feature, Some("db"));
    assert!(db.plugins.contains(&"DbPlugin"));
    assert!(
        !db.messages.is_empty(),
        "vmux_db should extract public Messages"
    );
    let (ex_path, ex_src) = db
        .example
        .expect("vmux_db should include examples/primitives/db.rs");
    assert_eq!(ex_path, "examples/primitives/db.rs");
    assert!(ex_src.contains("DbMigrationCompleted"));
    assert!(
        lookup_prehighlighted("rust", ex_src).is_some(),
        "vmux_db runnable example must be pre-highlighted at build time"
    );

    let time = find_crate("vmux_time").expect("vmux_time");
    assert!(
        time.resources.contains(&"Clock"),
        "vmux_time should extract public Resource Clock"
    );
    let (time_ex_path, time_ex_src) = time
        .example
        .expect("vmux_time should include examples/primitives/deadline.rs");
    assert_eq!(time_ex_path, "examples/primitives/deadline.rs");
    assert!(lookup_prehighlighted("rust", time_ex_src).is_some());

    let http = find_crate("vmux_http").expect("vmux_http");
    assert!(
        http.resources.contains(&"HttpRuntime"),
        "vmux_http should extract public Resource HttpRuntime"
    );

    let os = find_crate("vmux_os").expect("vmux_os");
    assert!(
        os.resources.contains(&"PowerState"),
        "vmux_os should extract public Resource PowerState from pub mod"
    );

    let secret = find_crate("vmux_secret").expect("vmux_secret");
    assert_eq!(secret.category, SdkCategory::StorageSecurity);
    assert!(!secret.wasm);
    assert_eq!(
        secret.example.map(|(p, _)| p),
        Some("examples/primitives/secret.rs")
    );

    let deeplink = find_crate("vmux_deeplink").expect("vmux_deeplink");
    assert_eq!(deeplink.category, SdkCategory::AppPlatform);
    assert!(!deeplink.wasm);
    assert_eq!(
        deeplink.example.map(|(p, _)| p),
        Some("examples/primitives/deeplink.rs")
    );

    for (crate_name, expected_path) in [
        ("vmux_window", "examples/primitives/tray.rs"),
        ("vmux_ui", "examples/primitives/ui_state_plugins.rs"),
        ("vmux_ecs", "examples/primitives/vocabulary.rs"),
        ("vmux_page", "examples/primitives/manifest_web_host.rs"),
    ] {
        let entry = find_crate(crate_name).unwrap_or_else(|| panic!("missing {crate_name}"));
        let (path, src) = entry
            .example
            .unwrap_or_else(|| panic!("{crate_name} missing expected example {expected_path}"));
        assert_eq!(path, expected_path);
        assert!(
            lookup_prehighlighted("rust", src).is_some(),
            "{crate_name} example {expected_path} must be pre-highlighted"
        );
    }

    assert!(
        filter_crates("DbPlugin", None, SdkCapabilityFilter::All)
            .iter()
            .any(|c| c.name == "vmux_db"),
        "search must match public API symbols"
    );
    assert!(
        filter_crates("HttpRuntime", None, SdkCapabilityFilter::All)
            .iter()
            .any(|c| c.name == "vmux_http"),
        "search must match public Resource symbols"
    );
    assert!(
        filter_crates(
            "",
            Some(SdkCategory::CoreEcs),
            SdkCapabilityFilter::Headless
        )
        .iter()
        .any(|c| c.name == "vmux_ecs"),
        "category + capability filter must include vmux_ecs"
    );
}

#[test]
fn sdk_crates_routes_round_trip_and_render_default_and_localized() {
    let cases = [
        ("/sdk/crates", Route::SdkCratesPage {}),
        (
            "/sdk/crates/vmux_db",
            Route::SdkCrateDetailPage {
                slug: "vmux_db".to_string(),
            },
        ),
        (
            "/ja/sdk/crates",
            Route::LocaleSdkCratesPage {
                lang: "ja".to_string(),
            },
        ),
        (
            "/ja/sdk/crates/vmux_db",
            Route::LocaleSdkCrateDetailPage {
                lang: "ja".to_string(),
                slug: "vmux_db".to_string(),
            },
        ),
    ];

    for (path, expected_route) in cases {
        let parsed: Route = path
            .parse()
            .unwrap_or_else(|e| panic!("failed to parse route {path}: {e:?}"));
        assert_eq!(parsed, expected_route);
        assert_eq!(parsed.to_string(), path);
        assert!(parsed.is_sdk(), "{path} must keep SDK top nav active");
    }

    let detail_en = Route::sdk_crate_detail(Locale::EnUs, "vmux_db");
    assert_eq!(
        detail_en.for_locale(Locale::Ja).to_string(),
        "/ja/sdk/crates/vmux_db"
    );
    assert_eq!(
        detail_en
            .for_locale(Locale::Ja)
            .for_locale(Locale::EnUs)
            .to_string(),
        "/sdk/crates/vmux_db"
    );

    let index_html = render_router_path("/sdk/crates");
    assert!(index_html.contains("data-sdk-crates-search"));
    assert!(index_html.contains("data-sdk-crate-card=\"vmux_db\""));
    assert!(index_html.contains("data-sdk-crate-card=\"vmux_ecs\""));
    assert!(index_html.contains("data-sdk-crate-card=\"vmux_ui\""));

    let db_html = render_router_path("/sdk/crates/vmux_db");
    assert!(db_html.contains("data-sdk-crate-detail=\"vmux_db\""));
    assert!(db_html.contains("cargo add vmux_sdk --features db"));
    assert!(db_html.contains("cargo add vmux_db"));
    assert!(db_html.contains("DbPlugin"));
    assert!(db_html.contains("examples/primitives/db.rs"));
    assert!(db_html.contains("href=\"/sdk/crates/vmux_ecs\""));

    let ui_crate_html = render_router_path("/sdk/crates/vmux_ui");
    assert!(ui_crate_html.contains("data-sdk-crate-detail=\"vmux_ui\""));
    assert!(ui_crate_html.contains("href=\"/ui\""));

    let time_html = render_router_path("/sdk/crates/vmux_time");
    assert!(time_html.contains("data-sdk-crate-detail=\"vmux_time\""));
    assert!(time_html.contains(Locale::EnUs.lookup("sdk-crates-api-resources")));
    assert!(time_html.contains("Clock"));
    assert!(time_html.contains("examples/primitives/deadline.rs"));

    let ja_detail_html = render_router_path("/ja/sdk/crates/vmux_db");
    assert!(ja_detail_html.contains(Locale::Ja.lookup("sdk-crates-install-title")));
    assert!(ja_detail_html.contains("href=\"/ja/sdk/crates/vmux_ecs\""));

    let sdk_html = render_router_path("/sdk");
    assert!(sdk_html.contains("href=\"/sdk/crates\""));
    assert!(sdk_html.contains("href=\"/sdk/crates/vmux_db\""));
}

#[test]
fn sdk_crates_i18n_keys_have_full_15_locale_parity() {
    assert_eq!(Locale::ALL.len(), 15);
    let en_keys: BTreeSet<&str> = Locale::EnUs
        .source()
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            let (k, _) = trimmed.split_once('=')?;
            let key = k.trim();
            key.starts_with("sdk-crates-").then_some(key)
        })
        .collect();
    assert!(en_keys.len() >= 50, "expected >= 50 sdk-crates-* keys");

    for locale in Locale::ALL {
        for &key in &en_keys {
            let val = locale.lookup(key);
            assert!(!val.is_empty(), "missing {key} in {}", locale.code());
        }
        if *locale != Locale::EnUs {
            for translated_key in [
                "sdk-crates-subtitle",
                "sdk-crates-search-placeholder",
                "sdk-crates-empty-title",
                "sdk-crates-deps-title",
                "sdk-crates-api-resources",
                "sdk-crates-example-title",
            ] {
                assert_ne!(
                    locale.lookup(translated_key),
                    Locale::EnUs.lookup(translated_key),
                    "key {translated_key} in {} was not translated",
                    locale.code()
                );
            }
        }
    }
}
