use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};
use vmux_ecs::cli::CliInvocation;

use super::*;

fn browser_page(url: &str) -> StagePage {
    StagePage {
        url: url.to_owned(),
        kind: "browser".to_owned(),
    }
}

fn invocation(pairs: &[(&str, &str)]) -> CliInvocation {
    let mut arguments = BTreeMap::new();
    for (key, value) in pairs {
        arguments.insert((*key).to_owned(), vec![OsString::from(value)]);
    }
    CliInvocation {
        command: "dx.checks.screenshot".into(),
        arguments,
    }
}

fn sample_catalog_dir() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let website = dir.path().join("website");
    fs::create_dir_all(&website).unwrap();
    fs::write(
        website.join("screenshots.ron"),
        r#"(
            presets: [
                (name: "hero", output: "out/hero.jpg", theme: Dark, pages: [], batch: false, layout: Row),
                (name: "split", output: "out/split.png", theme: Dark, pages: [(url: "https://example.com/"), (url: "vmux://a/")], batch: true, layout: Row),
                (name: "grid", output: "out/grid.png", theme: Light, pages: [(url: "https://example.com/"), (url: "vmux://a/"), (url: "vmux://terminal/", kind: "terminal")], batch: true, layout: PrimaryWithColumn),
            ],
        )"#,
    )
    .unwrap();
    dir
}

fn expand(mut plan: StudioScreenshotPlan, root: &Path) -> Result<Vec<ScreenshotRequest>> {
    plan.root = root.to_path_buf();
    Vec::<ScreenshotRequest>::try_from(&plan)
}

fn find_preset<'a>(catalog: &'a ScreenshotCatalog, name: &str) -> &'a ScreenshotPreset {
    let needle = name.trim().to_ascii_lowercase();
    catalog
        .presets
        .iter()
        .find(|preset| preset.name.to_ascii_lowercase() == needle)
        .unwrap()
}

#[test]
fn resolves_catalog_presets_standalone_output_and_overrides() {
    let dir = sample_catalog_dir();

    let default_step = StudioScreenshotPlan::try_from(&invocation(&[])).unwrap();
    let default_shots = expand(default_step, dir.path()).unwrap();
    assert_eq!(default_shots.len(), 1);
    assert_eq!(default_shots[0].output, dir.path().join("out/hero.jpg"));
    assert_eq!(default_shots[0].format, ImageFormat::Jpeg);
    assert_eq!(default_shots[0].backdrop, BackdropKind::Os);
    assert_eq!(default_shots[0].theme, BackdropTheme::Dark);
    assert_eq!(default_shots[0].padding, DEFAULT_PADDING);
    assert_eq!(default_shots[0].settle_ms, DEFAULT_SETTLE_MS);
    assert!(default_shots[0].stage_pages.is_empty());

    let split_step = StudioScreenshotPlan::try_from(&invocation(&[("preset", "split")])).unwrap();
    let split_shots = expand(split_step, dir.path()).unwrap();
    assert_eq!(split_shots[0].output, dir.path().join("out/split.png"));
    assert_eq!(split_shots[0].settle_ms, DEFAULT_STAGED_SETTLE_MS);
    assert_eq!(
        split_shots[0].stage_pages,
        vec![
            browser_page("https://example.com/"),
            browser_page("vmux://a/"),
        ]
    );

    let unstaged_step =
        StudioScreenshotPlan::try_from(&invocation(&[("preset", "split"), ("no-stage", "true")]))
            .unwrap();
    let unstaged = expand(unstaged_step, dir.path()).unwrap();
    assert!(unstaged[0].stage_pages.is_empty());
    assert_eq!(unstaged[0].settle_ms, DEFAULT_SETTLE_MS);

    let empty_dir = tempfile::tempdir().unwrap();
    let standalone_step = StudioScreenshotPlan::try_from(&invocation(&[
        ("out", "custom/shot.JPEG"),
        ("wallpaper", "assets/bg.png"),
        ("padding", "999"),
        ("page", "https://example.com/, terminal=vmux://terminal/"),
    ]))
    .unwrap();
    let standalone = expand(standalone_step, empty_dir.path()).unwrap();
    assert_eq!(standalone[0].backdrop, BackdropKind::Custom);
    assert_eq!(
        standalone[0].wallpaper,
        Some(empty_dir.path().join("assets/bg.png"))
    );
    assert_eq!(standalone[0].padding, MAX_PADDING);
    assert_eq!(
        standalone[0].stage_pages,
        vec![
            browser_page("https://example.com/"),
            StagePage {
                url: "vmux://terminal/".into(),
                kind: "terminal".into(),
            },
        ]
    );

    let all_step = StudioScreenshotPlan::try_from(&invocation(&[("all", "true")])).unwrap();
    let all_shots = expand(all_step, dir.path()).unwrap();
    assert_eq!(all_shots.len(), 2);
    assert_eq!(all_shots[0].output, dir.path().join("out/split.png"));
    assert_eq!(
        all_shots[1].arrangement,
        StageArrangement::PrimaryWithColumn
    );
    assert_eq!(all_shots[1].theme, BackdropTheme::Light);

    let fast_all_step =
        StudioScreenshotPlan::try_from(&invocation(&[("all", "true"), ("settle-ms", "300")]))
            .unwrap();
    let fast_all = expand(fast_all_step, dir.path()).unwrap();
    assert!(fast_all.iter().all(|shot| shot.settle_ms == 300));

    assert!(
        StudioScreenshotPlan::try_from(&invocation(&[("all", "true"), ("out", "single.png"),]))
            .is_err()
    );
    assert!(StudioScreenshotPlan::try_from(&invocation(&[("out", "shot.bmp")])).is_err());
    let missing_step = StudioScreenshotPlan::try_from(&invocation(&[("preset", "nope")])).unwrap();
    assert!(expand(missing_step, dir.path()).is_err());
    assert_eq!(
        ScreenshotOptions::try_from(&invocation(&[("pid", "4242")]))
            .unwrap()
            .pid,
        Some(4242)
    );
    assert!(ScreenshotOptions::try_from(&invocation(&[("pid", "0")])).is_err());
    assert!(ScreenshotOptions::try_from(&invocation(&[("pid", "2147483648")])).is_err());
}

#[test]
fn builds_staged_layouts_for_fallback_and_anchored_tabs() {
    let original = json!({
        "tabs": [
            {
                "id": "tab:1",
                "name": "Work",
                "is_active": true,
                "root": { "kind": "split", "direction": "row", "children": [] }
            }
        ],
        "focused": { "tab": "tab:1" }
    });
    let layout = StagedLayout {
        arrangement: StageArrangement::PrimaryWithColumn,
        pages: vec![
            browser_page("https://example.com/"),
            browser_page("vmux://a/"),
            StagePage {
                url: "vmux://terminal/".into(),
                kind: "terminal".into(),
            },
        ],
    };
    let staged = Value::try_from(stage::StageTreeBuilder {
        layout: &layout,
        original: &original,
    })
    .unwrap();
    let tabs = staged["tabs"].as_array().unwrap();
    assert_eq!(tabs.len(), 2);
    assert_eq!(tabs[0]["is_active"], false);
    assert_eq!(tabs[1]["name"], STAGED_TAB_NAME);
    assert_eq!(tabs[1]["is_active"], true);
    assert_valid_staged_node(&tabs[1]["root"]);

    let live = json!({
        "tabs": [{
            "id": "tab:1",
            "name": "",
            "is_active": true,
            "root": {
                "kind": "split",
                "id": "split:2",
                "direction": "row",
                "flex_weights": [1.0],
                "children": [{
                    "kind": "pane",
                    "id": "pane:3",
                    "is_zoomed": false,
                    "stacks": [{ "id": "stack:4", "url": "https://example.com/", "kind": "browser", "is_loading": false }]
                }]
            }
        }],
        "focused": { "tab": "tab:1", "pane": "pane:3", "stack": "stack:4" }
    });
    assert_eq!(
        Option::<String>::from(stage::LayoutSnapshot(&live)).as_deref(),
        Some("https://example.com/")
    );
    assert!(!bool::from(stage::LayoutSnapshot(&live)));

    let anchored_http = StagedLayout {
        arrangement: StageArrangement::Row,
        pages: vec![
            browser_page("https://example.com/"),
            browser_page("vmux://a/"),
        ],
    };
    assert_eq!(
        Option::<&str>::from(&anchored_http),
        Some("https://example.com/")
    );
    let built_http = Value::try_from(stage::StageTreeBuilder {
        layout: &anchored_http,
        original: &live,
    })
    .unwrap();
    assert_eq!(built_http["tabs"].as_array().unwrap().len(), 1);
    assert_eq!(built_http["tabs"][0]["root"]["id"], "split:2");
    assert_eq!(built_http["tabs"][0]["root"]["children"][0]["id"], "pane:3");
    assert_eq!(
        built_http["tabs"][0]["root"]["children"][1]["stacks"][0]["url"],
        "vmux://a/"
    );

    let single_vmux_layout = StagedLayout {
        arrangement: StageArrangement::Row,
        pages: vec![browser_page("vmux://single/")],
    };
    let single_vmux = Value::try_from(stage::StageTreeBuilder {
        layout: &single_vmux_layout,
        original: &live,
    })
    .unwrap();
    assert_eq!(
        single_vmux["tabs"][0]["root"]["children"][0]["id"],
        "pane:3"
    );
    assert_eq!(
        single_vmux["tabs"][0]["root"]["children"][1]["is_zoomed"],
        true
    );

    let multi_vmux_layout = StagedLayout {
        arrangement: StageArrangement::Row,
        pages: vec![browser_page("vmux://a/"), browser_page("vmux://b/")],
    };
    let multi_vmux = Value::try_from(stage::StageTreeBuilder {
        layout: &multi_vmux_layout,
        original: &live,
    })
    .unwrap();
    assert_eq!(
        multi_vmux["tabs"][0]["root"]["flex_weights"],
        json!([0.0, 1.0, 1.0])
    );

    let anchored_col_layout = StagedLayout {
        arrangement: StageArrangement::PrimaryWithColumn,
        pages: vec![
            browser_page("https://example.com/"),
            browser_page("vmux://a/"),
            browser_page("vmux://b/"),
        ],
    };
    let anchored_col = Value::try_from(stage::StageTreeBuilder {
        layout: &anchored_col_layout,
        original: &live,
    })
    .unwrap();
    assert_eq!(
        anchored_col["tabs"][0]["root"]["flex_weights"],
        json!([1.0, 1.0])
    );
    assert_eq!(
        anchored_col["tabs"][0]["root"]["children"][1]["flex_weights"],
        json!([1.0, 1.0])
    );
}

fn assert_valid_staged_node(node: &Value) {
    match node["kind"].as_str() {
        Some("split") => {
            for child in node["children"].as_array().unwrap() {
                assert_valid_staged_node(child);
            }
        }
        Some("pane") => {
            let stacks = node["stacks"].as_array().unwrap();
            assert!(!stacks.is_empty());
            for stack in stacks {
                let url = stack["url"].as_str().unwrap();
                let kind = stack["kind"].as_str().unwrap();
                assert!(!url.is_empty());
                assert!(matches!(kind, "browser" | "terminal"));
            }
        }
        other => panic!("unexpected node kind: {other:?}"),
    }
}

#[test]
fn clamps_capture_frame_and_formats_catalog() {
    let display = CaptureFrame {
        x: 0,
        y: 0,
        width: 1440,
        height: 900,
    };
    let centered = CaptureFrame {
        x: 200,
        y: 150,
        width: 1000,
        height: 600,
    };
    assert_eq!(
        CaptureFrame::try_from((centered, display, 72)).unwrap(),
        CaptureFrame {
            x: 128,
            y: 78,
            width: 1144,
            height: 744,
        }
    );
    assert_eq!(
        CaptureFrame::try_from((centered, display, DEFAULT_PADDING)).unwrap(),
        centered
    );

    let dir = sample_catalog_dir();
    let catalog =
        ScreenshotCatalog::try_from(dir.path().join(DEFAULT_PRESETS_PATH).as_path()).unwrap();
    let rendered = catalog.to_string();
    assert!(rendered.contains("hero"));
    assert!(rendered.contains("out/split.png"));
    assert!(rendered.contains("out/grid.png"));
    assert!(CaptureFrame::try_from("FRAME 128 78 1144 744").is_ok());
    assert!(CaptureFrame::try_from("FRAME 0 0 0 100").is_err());
}

#[test]
fn conversation_stage_resolves_random_named_and_override_agents() {
    let random_stage = ConversationStage {
        agent: AgentChoice::Random,
        prompt: "Summarize".into(),
        capture_on: CaptureTrigger::Complete,
        timeout_ms: DEFAULT_CONVERSATION_TIMEOUT_MS,
        cwd: None,
    };
    let available = vec!["claude".into(), "codex".into(), "gemini".into()];
    let first = AgentChoice::try_from((&random_stage, None, available.as_slice(), 42, 0))
        .unwrap()
        .to_string();
    let repeat = AgentChoice::try_from((&random_stage, None, available.as_slice(), 42, 0))
        .unwrap()
        .to_string();
    assert_eq!(first, repeat);
    assert!(available.contains(&first));
    let distinct: BTreeSet<_> = (0..12)
        .map(|idx| {
            AgentChoice::try_from((&random_stage, None, available.as_slice(), 42, idx))
                .unwrap()
                .to_string()
        })
        .collect();
    assert!(distinct.len() >= 2);
    assert_eq!(
        AgentChoice::try_from((&random_stage, Some("codex"), available.as_slice(), 42, 0))
            .unwrap()
            .to_string(),
        "codex"
    );
    assert!(AgentChoice::try_from((&random_stage, None, &[][..], 42, 0)).is_err());

    let named_stage = ConversationStage {
        agent: AgentChoice::Named("claude".into()),
        prompt: "Check".into(),
        capture_on: CaptureTrigger::AwaitingApproval,
        timeout_ms: 60_000,
        cwd: None,
    };
    assert_eq!(
        AgentChoice::try_from((&named_stage, None, available.as_slice(), 42, 0))
            .unwrap()
            .to_string(),
        "claude"
    );
}

#[test]
fn website_catalog_starts_with_conversation_demo_and_uses_gregor_profile_default() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap();
    let catalog = ScreenshotCatalog::try_from(root.join(DEFAULT_PRESETS_PATH).as_path()).unwrap();
    let hero = catalog.presets.first().unwrap();
    assert_eq!(hero.name, "hero");
    assert!(hero.conversation.is_some());
    assert_eq!(
        hero.conversation.as_ref().unwrap().agent,
        AgentChoice::Random
    );

    let approval = find_preset(&catalog, "agents-approval");
    assert_eq!(
        approval.conversation.as_ref().unwrap().capture_on,
        CaptureTrigger::AwaitingApproval
    );

    for slug in [
        "usecase-make-a-pr",
        "usecase-containers",
        "usecase-extend-vmux",
        "usecase-flight",
        "usecase-shopping",
        "usecase-cooking",
    ] {
        let preset = find_preset(&catalog, slug);
        assert!(preset.batch, "{slug}");
        assert_eq!(
            preset.conversation.as_ref().unwrap().agent,
            AgentChoice::Random,
            "{slug}"
        );
    }

    for preset in &catalog.presets {
        for page in &preset.pages {
            assert!(
                !page.url.to_ascii_lowercase().contains("vmux.ai"),
                "preset '{}' must not stage self-referential vmux.ai URL '{}'",
                preset.name,
                page.url
            );
        }
        if let Some(conversation) = &preset.conversation {
            assert!(
                !conversation.prompt.to_ascii_lowercase().contains("vmux.ai"),
                "preset '{}' prompt must not use self-referential vmux.ai content",
                preset.name
            );
        }
    }

    let step = StudioScreenshotPlan::try_from(&invocation(&[
        ("preset", "hero"),
        ("agent", "claude"),
        ("seed", "99"),
    ]))
    .unwrap();
    let shots = expand(step, &root).unwrap();
    assert_eq!(shots.len(), 1);
    assert_eq!(shots[0].agent.as_deref(), Some("claude"));
    assert_eq!(shots[0].seed, Some(99));
    assert_eq!(shots[0].profile, None);

    let custom_profile = StudioScreenshotPlan::try_from(&invocation(&[
        ("preset", "hero"),
        ("profile", "gregor"),
        ("no-stage", "true"),
    ]))
    .unwrap();
    let custom_shots = expand(custom_profile, &root).unwrap();
    assert_eq!(custom_shots[0].profile.as_deref(), Some("gregor"));
    assert!(custom_shots[0].conversation.is_none());
}

#[test]
fn screenshot_catalog_parses_implicit_some_identically_to_explicit_some() {
    let explicit = ScreenshotCatalog::try_from(
        r#"(
            presets: [(
                name: "hero",
                output: "out/hero.png",
                category: Some("overview"),
                conversation: Some((
                    agent: Named("claude"),
                    prompt: "Review PR",
                    cwd: Some("workspace"),
                )),
            )],
        )"#,
    )
    .unwrap();
    let implicit = ScreenshotCatalog::try_from(
        r#"(
            presets: [(
                name: "hero",
                output: "out/hero.png",
                category: "overview",
                conversation: (
                    agent: Named("claude"),
                    prompt: "Review PR",
                    cwd: "workspace",
                ),
            )],
        )"#,
    )
    .unwrap();
    assert_eq!(explicit, implicit);
}
