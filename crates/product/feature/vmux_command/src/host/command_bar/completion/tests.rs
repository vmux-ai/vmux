use super::*;
use bevy_cef::prelude::Browsers;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering as AtomicOrdering},
};
use std::task::{Wake, Waker};
use vmux_api::UiStatePatch;
use vmux_api::command_bar::{CommandBarUiState, PathCompleteRequest};
use vmux_ecs::UiStateWrite;
use vmux_ecs::search::{Ready, Request, SearchPlugin, State};

#[derive(Resource, Default)]
struct RecordedResponses(Vec<(Entity, PathCompleteResponse)>);

impl RecordedResponses {
    fn capture(trigger: On<UiStateWrite<CommandBarUiState>>, mut recorded: ResMut<Self>) {
        if let Some(response) = <vmux_api::command_bar::CommandBarUiStatePatch as UiStatePatch<
            PathCompleteResponse,
        >>::payload(
            vmux_ecs::UiStateWriteOps(trigger.event()).update()
        ) {
            recorded.0.push((
                vmux_ecs::UiStateWriteOps(trigger.event()).webview(),
                response.clone(),
            ));
        }
    }
}

struct WalkFixture;

impl WalkFixture {
    fn files(paths: &[&str]) -> RootWalkResult {
        let mut result = RootWalkResult::default();
        for path in paths {
            result
                .paths
                .push(WalkedPath::new((*path).to_string(), false));
        }
        result
    }

    fn synthetic(count: usize) -> RootWalkResult {
        let areas = [
            "crates", "apps", "packages", "services", "libs", "tools", "infra", "docs",
        ];
        let kinds = [
            "Handler",
            "Service",
            "Model",
            "View",
            "Router",
            "Client",
            "Store",
            "Widget",
            "Adapter",
            "Registry",
            "設定",
            "Café",
            "İstanbul",
            "Größe",
        ];
        let extensions = ["rs", "ts", "tsx", "py", "go", "css", "md", "json"];
        let mut result = RootWalkResult::default();
        let mut at = 0usize;
        while result.paths.len() < count {
            let area = areas[at % areas.len()];
            let package = at % 900;
            let module = (at / 7) % 60;
            let kind = kinds[(at / 3) % kinds.len()];
            let extension = extensions[(at / 11) % extensions.len()];
            result.paths.push(WalkedPath::new(
                format!(
                    "{area}/pkg_{package:03}/src/module_{module:02}/{kind}Impl{at}.{extension}"
                ),
                false,
            ));
            at += 1;
        }
        result
    }
}

#[test]
fn path_query_lists_directories_then_visible_files_then_hidden_files() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("folder")).unwrap();
    std::fs::write(root.path().join("file"), "").unwrap();
    std::fs::write(root.path().join(".hidden"), "").unwrap();

    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), CompletionPlugin))
        .init_resource::<bevy_cef::prelude::BinIpcEventRawBuffer>()
        .init_resource::<RecordedResponses>()
        .add_observer(RecordedResponses::capture);
    app.insert_non_send(Browsers::default());
    app.world_mut()
        .spawn(CommandBarWorkspaceSnapshot::default());
    app.world_mut().spawn(CommandBarWorkSnapshot::default());
    app.world_mut().spawn(CommandBarProjectRoots::default());
    let surface = app.world_mut().spawn_empty().id();
    app.world_mut()
        .non_send_mut::<Browsers>()
        .set_externally_hosted(surface);
    app.update();

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: surface,
        payload: PathCompleteRequest {
            request_id: 1,
            query: format!("{}/", root.path().display()),
        },
    });
    let mut names = Vec::new();
    for _ in 0..200 {
        app.update();
        if let Some((_, response)) = app
            .world()
            .resource::<RecordedResponses>()
            .0
            .iter()
            .rev()
            .find(|(entity, response)| *entity == surface && response.request_id == 1)
        {
            names = response
                .completions
                .iter()
                .map(|entry| entry.name.clone())
                .collect();
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    assert_eq!(names, ["folder/", "file", ".hidden"]);
}

#[test]
fn the_prefilter_never_rejects_a_path_the_scorer_would_have_matched() {
    let walked = WalkFixture::synthetic(20_000);
    let terms = [
        "handler",
        "設定",
        "İstanbul",
        "Café",
        "Größe",
        "42",
        "impl7",
        "a",
        "z9",
        "router.ts",
    ];
    for term in terms {
        let term = term.to_lowercase();
        let needed = WalkedPathScorer::mask_for(&term);
        for path in &walked.paths {
            let folded = path.folded.as_deref().unwrap_or(path.relative.as_str());
            if WalkedPathScorer::score_term(folded, &term).is_none() {
                continue;
            }
            assert_eq!(
                path.mask & needed,
                needed,
                "{term:?} matched {:?} but the prefilter rejected it",
                path.relative
            );
        }
    }
}

#[test]
fn a_monorepo_sized_index_ranks_a_late_best_hit_over_the_matches_before_it() {
    let mut walked = WalkFixture::synthetic(300_000);
    walked
        .paths
        .push(WalkedPath::new("handler.rs".to_string(), false));
    let ranked = CompletionRanker(&[(Path::new("/code/monorepo"), &walked)])
        .rank(None, &[], "handler", 1)
        .unwrap()
        .completions;

    assert!(
        ranked.len() > 1,
        "nothing competed with the late hit, so its placement proves nothing"
    );
    assert_eq!(ranked[0].name, "handler.rs");
}

#[test]
fn the_ranker_reports_how_many_matched_even_though_it_ships_only_the_best() {
    let mut walked = RootWalkResult::default();
    for at in 0..(CompletionRanker::MAX_RESULTS + 25) {
        walked
            .paths
            .push(WalkedPath::new(format!("src/dir_{at:03}/main.rs"), false));
    }
    walked
        .paths
        .push(WalkedPath::new("docs/readme.md".to_string(), false));

    let ranked = CompletionRanker(&[(Path::new("/code/monorepo"), &walked)])
        .rank(None, &[], "main.rs", 1)
        .unwrap();

    assert_eq!(ranked.completions.len(), CompletionRanker::MAX_RESULTS);
    assert_eq!(ranked.total as usize, CompletionRanker::MAX_RESULTS + 25);
}

#[test]
fn a_basename_hit_outranks_a_scattered_path_hit() {
    let walked = WalkFixture::files(&["crates/sdk/vmux_ecs/src/handler.rs", "docs/h/a/n/dler.md"]);
    let ranked = CompletionRanker(&[(Path::new("/root"), &walked)])
        .rank(None, &[], "handler", 1)
        .unwrap()
        .completions;
    assert_eq!(ranked[0].name, "crates/sdk/vmux_ecs/src/handler.rs");
}

#[test]
fn a_path_fragment_query_matches_across_separators() {
    let walked = WalkFixture::files(&[
        "crates/feature/vmux_command/src/page.rs",
        "crates/sdk/vmux_ui/src/page.rs",
    ]);
    let ranked = CompletionRanker(&[(Path::new("/root"), &walked)])
        .rank(None, &[], "command/page", 1)
        .unwrap()
        .completions;
    assert_eq!(ranked.len(), 1);
    assert_eq!(ranked[0].name, "crates/feature/vmux_command/src/page.rs");
}

#[test]
fn a_query_whose_letters_are_out_of_order_does_not_match() {
    assert!(WalkedPathScorer::score_term("src/handler.rs", "rendlah").is_none());
}

#[test]
fn every_space_separated_term_must_match_the_same_path() {
    let walked = WalkFixture::files(&[
        "crates/app/vmux_mobile/src/main.rs",
        "crates/app/vmux_desktop/src/main.rs",
    ]);
    let ranked = CompletionRanker(&[(Path::new("/root"), &walked)])
        .rank(None, &[], "mobile main.rs", 1)
        .unwrap()
        .completions;

    let named: Vec<&str> = ranked.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(named, ["crates/app/vmux_mobile/src/main.rs"]);
}

#[test]
fn a_hit_in_every_project_is_ranked_together_and_named_by_its_project() {
    let dashboard = WalkFixture::files(&["src/main.rs"]);
    let vmux = WalkFixture::files(&["src/main.rs"]);
    let ranked = CompletionRanker(&[
        (Path::new("/code/dashboard"), &dashboard),
        (Path::new("/code/vmux"), &vmux),
    ])
    .rank(None, &[], "main", 1)
    .unwrap()
    .completions;

    let named: Vec<(&str, &str)> = ranked
        .iter()
        .map(|entry| (entry.project.as_str(), entry.name.as_str()))
        .collect();
    assert_eq!(
        named,
        [("dashboard", "src/main.rs"), ("vmux", "src/main.rs")]
    );
    let opened: Vec<&str> = ranked
        .iter()
        .map(|entry| entry.full_path.as_str())
        .collect();
    assert_eq!(
        opened,
        ["/code/dashboard/src/main.rs", "/code/vmux/src/main.rs"]
    );
}

#[test]
fn a_better_hit_in_a_later_project_outranks_a_worse_hit_in_the_first() {
    let first = WalkFixture::files(&["src/unrelated_handler_helper.rs"]);
    let second = WalkFixture::files(&["handler.rs"]);
    let ranked = CompletionRanker(&[(Path::new("/a"), &first), (Path::new("/b"), &second)])
        .rank(None, &[], "handler", 1)
        .unwrap()
        .completions;

    assert_eq!(ranked[0].project, "b");
    assert_eq!(ranked[0].name, "handler.rs");
}

#[test]
fn the_active_project_lifts_a_deep_hit_over_a_shallow_one_elsewhere() {
    let dashboard = WalkFixture::files(&["src/main.rs"]);
    let vmux = WalkFixture::files(&["client/crates/app/vmux_mobile/src/main.rs"]);
    let roots = [
        (Path::new("/code/dashboard"), &dashboard),
        (Path::new("/code/vmux"), &vmux),
    ];

    let cold = CompletionRanker(&roots)
        .rank(None, &[], "main.rs", 1)
        .unwrap()
        .completions;
    assert_eq!(
        cold[0].project, "dashboard",
        "the shallow path wins on its own, so the lift is what this test measures"
    );

    let lifted = CompletionRanker(&roots)
        .rank(Some(Path::new("/code/vmux")), &[], "main.rs", 1)
        .unwrap()
        .completions;
    assert_eq!(lifted[0].project, "vmux");
    assert_eq!(lifted[0].name, "client/crates/app/vmux_mobile/src/main.rs");
}

#[test]
fn an_exact_name_match_elsewhere_outranks_a_scattered_hit_in_the_active_project() {
    let active = WalkFixture::files(&["docs/h/a/n/dler.md"]);
    let other = WalkFixture::files(&["handler.rs"]);
    let ranked = CompletionRanker(&[
        (Path::new("/code/active"), &active),
        (Path::new("/code/other"), &other),
    ])
    .rank(Some(Path::new("/code/active")), &[], "handler", 1)
    .unwrap()
    .completions;

    assert_eq!(ranked[0].project, "other");
    assert_eq!(ranked[0].name, "handler.rs");
}

#[test]
fn a_recently_opened_file_outranks_an_equally_named_cold_one() {
    let first = WalkFixture::files(&["src/main.rs"]);
    let second = WalkFixture::files(&["src/main.rs"]);
    let roots = [
        (Path::new("/code/first"), &first),
        (Path::new("/code/second"), &second),
    ];

    let cold = CompletionRanker(&roots)
        .rank(None, &[], "main", 1)
        .unwrap()
        .completions;
    assert_eq!(
        cold[0].project, "first",
        "the two score alike, so order alone decides until recency speaks"
    );

    let recent = Sources::extract_recent_paths(&[CommandBarRecentFile {
        url: "file:///code/second/src/main.rs".to_string(),
        title: String::new(),
    }]);
    let lifted = CompletionRanker(&roots)
        .rank(None, &recent, "main", 1)
        .unwrap()
        .completions;
    assert_eq!(lifted[0].project, "second");
}

#[test]
fn ranked_entries_carry_an_absolute_path_for_opening() {
    let walked = WalkFixture::files(&["src/main.rs"]);
    let ranked = CompletionRanker(&[(Path::new("/root"), &walked)])
        .rank(None, &[], "main", 1)
        .unwrap()
        .completions;
    assert_eq!(ranked[0].full_path, "/root/src/main.rs");
}

#[test]
fn a_folder_named_by_the_query_outranks_every_file_inside_it() {
    let walked = RootWalkResult {
        paths: vec![
            WalkedPath::new("apps/mobile".to_string(), true),
            WalkedPath::new("apps/mobile/index.ts".to_string(), false),
            WalkedPath::new("apps/mobile/src/mobile_shell.ts".to_string(), false),
            WalkedPath::new("apps/web/mobile_breakpoints.css".to_string(), false),
        ],
        partial: false,
    };
    let ranked = CompletionRanker(&[(Path::new("/root"), &walked)])
        .rank(None, &[], "mobile", 1)
        .unwrap()
        .completions;

    assert_eq!(ranked[0].name, "apps/mobile");
    assert!(ranked[0].is_dir);
    assert_eq!(ranked[0].full_path, "/root/apps/mobile");
}

#[test]
fn the_walk_indexes_folders_beside_the_files_they_hold() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    std::fs::create_dir_all(dir.path().join("apps/mobile")).unwrap();
    std::fs::write(dir.path().join("apps/mobile/index.ts"), "").unwrap();

    let mut named = Vec::new();
    for path in &RootWalkResult::scan(dir.path()).paths {
        let suffix = if path.is_dir { "/" } else { "" };
        named.push(format!("{}{suffix}", path.relative));
    }
    named.sort();
    assert_eq!(
        named,
        vec![
            "apps/".to_string(),
            "apps/mobile/".to_string(),
            "apps/mobile/index.ts".to_string(),
        ]
    );
}

#[test]
fn the_walk_obeys_gitignore_instead_of_a_hardcoded_name_list() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    std::fs::write(dir.path().join(".gitignore"), "generated/\n").unwrap();
    std::fs::create_dir_all(dir.path().join("generated")).unwrap();
    std::fs::write(dir.path().join("generated/noise.rs"), "").unwrap();
    std::fs::create_dir_all(dir.path().join("vendor")).unwrap();
    std::fs::write(dir.path().join("vendor/real_source.rs"), "").unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/main.rs"), "").unwrap();

    let mut named = Vec::new();
    for path in &RootWalkResult::scan(dir.path()).paths {
        let suffix = if path.is_dir { "/" } else { "" };
        named.push(format!("{}{suffix}", path.relative));
    }
    named.sort();
    assert_eq!(
        named,
        vec![
            "src/".to_string(),
            "src/main.rs".to_string(),
            "vendor/".to_string(),
            "vendor/real_source.rs".to_string(),
        ]
    );
}

#[test]
fn a_walk_that_hits_its_ceiling_drops_the_rest_and_owns_up_to_it() {
    let walk = RootWalkResult::default()
        .with_capped_entry("apps/mobile".to_string(), true, 2)
        .with_capped_entry("apps/mobile/index.ts".to_string(), false, 2);
    assert!(!walk.partial);

    let walk = walk.with_capped_entry("apps/mobile/late.ts".to_string(), false, 2);
    assert!(walk.partial);
    assert_eq!(walk.paths.len(), 2);
}

#[test]
fn canonical_root_entities_walk_and_answer_waiting_surfaces() {
    let one = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(one.path().join(".git")).unwrap();
    std::fs::create_dir_all(one.path().join("alpha")).unwrap();
    std::fs::write(one.path().join("alpha/marker_one.rs"), "").unwrap();

    let two = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(two.path().join(".git")).unwrap();
    std::fs::create_dir_all(two.path().join("beta")).unwrap();
    std::fs::write(two.path().join("beta/marker_two.rs"), "").unwrap();

    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), CompletionPlugin))
        .init_resource::<bevy_cef::prelude::BinIpcEventRawBuffer>()
        .init_resource::<RecordedResponses>()
        .add_observer(RecordedResponses::capture);
    app.insert_non_send(Browsers::default());
    app.world_mut()
        .spawn(CommandBarWorkspaceSnapshot::default());
    app.world_mut().spawn(CommandBarWorkSnapshot::default());
    app.world_mut().spawn(CommandBarProjectRoots {
        roots: vec![
            one.path().to_string_lossy().into_owned(),
            two.path().to_string_lossy().into_owned(),
        ],
        active: None,
    });
    let surface = app.world_mut().spawn_empty().id();
    app.world_mut()
        .non_send_mut::<Browsers>()
        .set_externally_hosted(surface);
    app.update();

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: surface,
        payload: PathCompleteRequest {
            request_id: 7,
            query: "marker".to_string(),
        },
    });
    let mut names = Vec::new();
    for _ in 0..200 {
        app.update();
        if let Some((_, response)) = app
            .world()
            .resource::<RecordedResponses>()
            .0
            .iter()
            .rev()
            .find(|(entity, response)| {
                *entity == surface && response.request_id == 7 && response.completions.len() == 2
            })
        {
            names = response
                .completions
                .iter()
                .map(|entry| entry.name.clone())
                .collect();
            names.sort();
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(names, ["alpha/marker_one.rs", "beta/marker_two.rs"]);
    assert!(
        app.world()
            .get::<PendingProjectCompletion>(surface)
            .is_none()
    );

    let mut roots_query = app.world_mut().query::<&mut CommandBarProjectRoots>();
    roots_query.single_mut(app.world_mut()).unwrap().roots =
        vec![one.path().to_string_lossy().into_owned()];
    app.update();
    let remaining = app
        .world_mut()
        .query::<&CompletionRoot>()
        .iter(app.world())
        .count();
    assert_eq!(remaining, 1);
}

struct PathSearch;

struct CounterWake(AtomicUsize);

impl Wake for CounterWake {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, AtomicOrdering::Relaxed);
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.fetch_add(1, AtomicOrdering::Relaxed);
    }
}

fn forward_path_search(trigger: On<Ready<PathSearch>>, mut commands: Commands) {
    let ready = trigger.event();
    commands.trigger(vmux_ecs::UiEvent {
        page: ready.target,
        payload: PathCompleteRequest {
            request_id: ready.revision,
            query: ready.query.clone(),
        },
    });
}

#[test]
fn search_debounce_starts_filesystem_path_completion_and_wakes_loop() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("folder")).unwrap();
    std::fs::write(root.path().join("file"), "").unwrap();

    let counter = Arc::new(CounterWake(AtomicUsize::new(0)));
    let mut app = App::new();
    app.insert_resource(JobWake(Waker::from(counter.clone())))
        .add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            SearchPlugin::<PathSearch>::new(Duration::from_millis(1)),
            CompletionPlugin,
        ))
        .init_resource::<bevy_cef::prelude::BinIpcEventRawBuffer>()
        .init_resource::<RecordedResponses>()
        .add_observer(RecordedResponses::capture)
        .add_observer(forward_path_search);
    app.insert_non_send(Browsers::default());
    app.world_mut()
        .spawn(CommandBarWorkspaceSnapshot::default());
    app.world_mut().spawn(CommandBarWorkSnapshot::default());
    app.world_mut().spawn(CommandBarProjectRoots::default());
    let surface = app.world_mut().spawn(State::<PathSearch>::default()).id();
    app.world_mut()
        .non_send_mut::<Browsers>()
        .set_externally_hosted(surface);
    app.update();

    app.world_mut().trigger(Request::<PathSearch>::new(
        surface,
        format!("{}/", root.path().display()),
    ));
    app.world_mut().flush();
    std::thread::sleep(Duration::from_millis(5));
    counter.0.store(0, AtomicOrdering::Relaxed);

    app.update();

    assert!(app.world().get::<PathCompletionRequest>(surface).is_none());
    assert!(counter.0.load(AtomicOrdering::Relaxed) >= 1);

    let mut names = Vec::new();
    for _ in 0..200 {
        if let Some((_, response)) = app
            .world()
            .resource::<RecordedResponses>()
            .0
            .iter()
            .rev()
            .find(|(entity, response)| *entity == surface && response.request_id == 1)
        {
            names = response
                .completions
                .iter()
                .map(|entry| entry.name.clone())
                .collect();
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
        app.update();
    }
    assert_eq!(names, ["folder/", "file"]);
}
