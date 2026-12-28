use std::path::Path;
use vmux_cef::prelude::Browsers;

use super::*;
use vmux_contract::event::ExplorerSearchRequest;
use vmux_test::{TestCorePlugins, TestTempDir};

#[derive(Resource, Default)]
struct CapturedResults(Vec<ExplorerSearchCompleted>);

#[derive(Resource, Default)]
struct CapturedPagination(Vec<ExplorerSearchPaginationUiState>);

struct SearchFixture {
    dir: TestTempDir,
    app: App,
    view: Entity,
}

impl SearchFixture {
    fn new() -> Self {
        let dir = TestTempDir::new("vmux-ed-search").expect("tempdir");
        dir.create_dir(".git").expect("git");
        let anchor = dir.write_file("anchor.rs", "").expect("anchor");
        let mut app = App::new();
        app.add_plugins((
            (
                bevy_app::TaskPoolPlugin::default(),
                bevy_time::TimePlugin,
                TestCorePlugins,
            ),
            crate::contract::ContractPlugin,
            SearchPlugin,
        ))
        .init_non_send::<Browsers>()
        .init_resource::<CapturedResults>()
        .init_resource::<CapturedPagination>()
        .add_observer(Self::capture)
        .add_observer(Self::capture_pagination);
        let view = app.world_mut().spawn(FileView { path: anchor }).id();
        Self { dir, app, view }
    }

    fn capture(trigger: On<ExplorerSearchCompleted>, mut results: ResMut<CapturedResults>) {
        results.0.push(ExplorerSearchCompleted {
            entity: trigger.entity,
            generation: trigger.generation,
            root: trigger.root.clone(),
            query: trigger.query.clone(),
            regex: trigger.regex,
            case_sensitive: trigger.case_sensitive,
            whole_word: trigger.whole_word,
            files: trigger.files.clone(),
            capped: trigger.capped,
        });
    }

    fn capture_pagination(
        trigger: On<UiStateWrite<ExplorerSearchPaginationUiState>>,
        mut states: ResMut<CapturedPagination>,
    ) {
        let state = <ExplorerSearchPaginationUiState as vmux_api::UiState>::from_updates(
            states.0.last().cloned(),
            vec![trigger.event().update.clone()],
        );
        states.0.push(state);
    }

    fn wait_completed(&mut self) -> ExplorerSearchCompleted {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            self.app.update();
            if let Some(found) = self
                .app
                .world_mut()
                .resource_mut::<CapturedResults>()
                .0
                .pop()
            {
                return found;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "search did not complete"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    fn write(&mut self, relative: &str, body: &str) -> &mut Self {
        let path = self.dir.path().join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("parent");
        }
        std::fs::write(path, body).expect("write");
        self
    }

    fn search(&mut self, request: ExplorerSearchRequest) -> ExplorerSearchCompleted {
        self.app
            .world_mut()
            .resource_mut::<CapturedResults>()
            .0
            .clear();
        self.app.world_mut().trigger(ExplorerSearchRunRequest {
            entity: self.view,
            generation: 1,
            query: request.query,
            regex: request.regex,
            case_sensitive: request.case_sensitive,
            whole_word: request.whole_word,
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            self.app.update();
            if let Some(found) = self
                .app
                .world_mut()
                .resource_mut::<CapturedResults>()
                .0
                .pop()
            {
                return found;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "search did not complete"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    fn named(&mut self, request: ExplorerSearchRequest) -> Vec<String> {
        let mut named = Vec::new();
        let root = self.dir.path().to_path_buf();
        for file in self.search(request).files {
            let relative = Path::new(&file.path)
                .strip_prefix(&root)
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or(file.path);
            for hit in file.matches {
                named.push(format!("{relative}:{}", hit.line));
            }
        }
        named.sort();
        named
    }

    fn hits(&mut self, query: &str) -> Vec<String> {
        self.named(ExplorerSearchRequest {
            query: query.to_string(),
            regex: false,
            case_sensitive: false,
            whole_word: false,
        })
    }

    fn words(&mut self, query: &str, regex: bool) -> Vec<String> {
        self.named(ExplorerSearchRequest {
            query: query.to_string(),
            regex,
            case_sensitive: false,
            whole_word: true,
        })
    }
}

#[test]
fn a_gitignored_file_is_not_searched() {
    let mut project = SearchFixture::new();
    project
        .write(".gitignore", "secret.txt\nbuilt/\n")
        .write("secret.txt", "needle")
        .write("built/out.txt", "needle")
        .write("src/main.rs", "needle");

    assert_eq!(project.hits("needle"), vec!["src/main.rs:1".to_string()]);
}

#[test]
fn a_binary_file_is_skipped_but_its_text_neighbour_is_not() {
    let mut project = SearchFixture::new();
    project.write("keep.txt", "needle");
    std::fs::write(project.dir.path().join("blob.bin"), b"need\0le needle").expect("blob");

    assert_eq!(project.hits("needle"), vec!["keep.txt:1".to_string()]);
}

#[test]
fn a_match_reports_its_one_based_line_and_utf16_columns() {
    let mut project = SearchFixture::new();
    project.write("src/lib.rs", "first\nlet \u{1F600} = \"needle\";  \n");

    let found = project.search(ExplorerSearchRequest {
        query: "needle".to_string(),
        regex: false,
        case_sensitive: true,
        whole_word: false,
    });

    assert_eq!(found.files.len(), 1);
    let hits = &found.files[0].matches;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].line, 2);
    assert_eq!(hits[0].col, 10);
    assert_eq!(hits[0].end_col, 16);
    assert_eq!(hits[0].preview, "let \u{1F600} = \"needle\";");
}

#[test]
fn a_case_sensitive_search_rejects_what_an_insensitive_one_accepts() {
    let mut project = SearchFixture::new();
    project.write("src/lib.rs", "Needle");

    let sensitive = project.search(ExplorerSearchRequest {
        query: "needle".to_string(),
        regex: false,
        case_sensitive: true,
        whole_word: false,
    });
    assert!(sensitive.files.is_empty());
    assert_eq!(project.hits("needle"), vec!["src/lib.rs:1".to_string()]);
}

#[test]
fn a_plain_query_matches_regex_metacharacters_literally() {
    let mut project = SearchFixture::new();
    project.write("a.txt", "a.c").write("b.txt", "abc");

    assert_eq!(project.hits("a.c"), vec!["a.txt:1".to_string()]);
}

#[test]
fn a_regex_query_matches_by_pattern() {
    let mut project = SearchFixture::new();
    project.write("a.txt", "a.c").write("b.txt", "abc");

    let found = project.search(ExplorerSearchRequest {
        query: "a.c".to_string(),
        regex: true,
        case_sensitive: false,
        whole_word: false,
    });

    assert_eq!(found.files.len(), 2);
}

#[test]
fn blank_and_unparseable_queries_spawn_no_search_operation() {
    let mut project = SearchFixture::new();
    for (query, regex) in [("   ", false), ("[unclosed", true)] {
        project.app.world_mut().trigger(ExplorerSearchRunRequest {
            entity: project.view,
            generation: 1,
            query: query.to_string(),
            regex,
            case_sensitive: false,
            whole_word: false,
        });
        project.app.update();
        assert_eq!(
            project
                .app
                .world_mut()
                .query::<&SearchRun>()
                .iter(project.app.world())
                .count(),
            0
        );
    }
}

#[test]
fn clearing_search_cancels_active_search_and_drops_late_results() {
    let mut project = SearchFixture::new();
    project.write("src/lib.rs", "needle\n");
    project.app.world_mut().trigger(ExplorerSearchRunRequest {
        entity: project.view,
        generation: 1,
        query: "needle".to_string(),
        regex: false,
        case_sensitive: false,
        whole_word: false,
    });
    project.app.world_mut().flush();
    project
        .app
        .world_mut()
        .trigger(ExplorerSearchCancelRequest {
            entity: project.view,
        });
    for _ in 0..50 {
        project.app.update();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(
        project
            .app
            .world()
            .resource::<CapturedResults>()
            .0
            .is_empty()
    );
}

#[test]
fn one_file_cannot_crowd_out_the_rest_of_the_results() {
    let mut project = SearchFixture::new();
    let max_per_file = ContentSearchConfig::default().max_matches_per_file;
    let mut noisy = String::new();
    for _ in 0..(max_per_file * 2) {
        noisy.push_str("needle\n");
    }
    project
        .write("noisy.txt", &noisy)
        .write("quiet.txt", "needle");

    let found = project.search(ExplorerSearchRequest {
        query: "needle".to_string(),
        regex: false,
        case_sensitive: false,
        whole_word: false,
    });

    let mut noisy = None;
    let mut quiet = None;
    for file in &found.files {
        if file.path.ends_with("noisy.txt") {
            noisy = Some(file);
        }
        if file.path.ends_with("quiet.txt") {
            quiet = Some(file);
        }
    }
    let noisy = noisy.expect("noisy file");
    assert_eq!(noisy.matches.len(), max_per_file);
    assert!(noisy.capped);
    let quiet = quiet.expect("quiet file");
    assert_eq!(quiet.matches.len(), 1);
    assert!(!quiet.capped);
    assert!(!found.capped);
}

#[test]
fn a_file_reports_every_hit_it_holds_under_one_entry() {
    let mut project = SearchFixture::new();
    project
        .write("src/lib.rs", "needle\nquiet\nneedle\n")
        .write("src/other.rs", "needle\n");

    let found = project.search(ExplorerSearchRequest {
        query: "needle".to_string(),
        regex: false,
        case_sensitive: false,
        whole_word: false,
    });

    assert_eq!(found.files.len(), 2);
    for file in &found.files {
        let expected = if file.path.ends_with("lib.rs") { 2 } else { 1 };
        assert_eq!(file.matches.len(), expected);
        assert!(!file.capped);
    }
}

#[test]
fn a_whole_word_literal_rejects_the_hits_buried_inside_longer_words() {
    let mut project = SearchFixture::new();
    project
        .write("bare.txt", "let value = 1")
        .write("prefixed.txt", "let revalue = 1")
        .write("suffixed.txt", "let valuegram = 1")
        .write("punctuated.txt", "let (value) = 1");

    assert_eq!(
        project.words("value", false),
        vec!["bare.txt:1".to_string(), "punctuated.txt:1".to_string()]
    );
}

#[test]
fn a_whole_word_literal_with_no_word_edge_still_matches() {
    let mut project = SearchFixture::new();
    project
        .write("arrow.rs", "fn f() -> T")
        .write("plain.rs", "let a - b = 1");

    assert_eq!(project.words("->", false), vec!["arrow.rs:1".to_string()]);
}

#[test]
fn a_whole_word_literal_bounds_only_the_end_that_is_a_word() {
    let mut project = SearchFixture::new();
    project
        .write("bare.txt", "call .value here")
        .write("glued.txt", "call .valuegram here");

    assert_eq!(
        project.words(".value", false),
        vec!["bare.txt:1".to_string()]
    );
}

#[test]
fn a_whole_word_regex_bounds_the_whole_alternation() {
    let mut project = SearchFixture::new();
    project
        .write("bare.txt", "one two")
        .write("glued.txt", "oneself twofold");

    assert_eq!(
        project.words("one\\|two", true),
        vec!["bare.txt:1".to_string()]
    );
}

#[test]
fn paginated_search_loads_page_one_then_load_more_pages_without_duplicates() {
    let mut project = SearchFixture::new();
    *project
        .app
        .world_mut()
        .query::<&mut SearchPagePolicy>()
        .single_mut(project.app.world_mut())
        .unwrap() = SearchPagePolicy {
        page_matches: 3,
        max_matches_per_file: 1,
        max_pages: 10,
    };
    for index in 0..7 {
        project.write(&format!("src/file_{index:02}.rs"), "needle\n");
    }

    let page_one = project.search(ExplorerSearchRequest {
        query: "needle".to_string(),
        regex: false,
        case_sensitive: false,
        whole_word: false,
    });
    assert_eq!(page_one.files.len(), 3);
    assert!(page_one.capped);
    let last_state = project
        .app
        .world()
        .resource::<CapturedPagination>()
        .0
        .last()
        .cloned()
        .expect("pagination state");
    assert_eq!(last_state.page_count, 1);
    assert!(last_state.has_more);
    assert!(!last_state.loading_more);

    project.app.world_mut().trigger(UiEvent {
        page: project.view,
        payload: ExplorerSearchLoadMoreRequest,
    });
    let page_two = project.wait_completed();
    assert_eq!(page_two.files.len(), 6);
    assert!(page_two.capped);
    let unique_two: HashSet<&str> = page_two.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(unique_two.len(), 6);

    project.app.world_mut().trigger(UiEvent {
        page: project.view,
        payload: ExplorerSearchLoadMoreRequest,
    });
    let page_three = project.wait_completed();
    assert_eq!(page_three.files.len(), 7);
    assert!(!page_three.capped);
    let unique_three: HashSet<&str> = page_three.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(unique_three.len(), 7);
    let final_state = project
        .app
        .world()
        .resource::<CapturedPagination>()
        .0
        .last()
        .cloned()
        .expect("final pagination state");
    assert_eq!(final_state.page_count, 3);
    assert!(!final_state.has_more);
    assert!(!final_state.loading_more);
}

#[test]
fn query_change_cancels_stale_in_flight_search_and_delivers_only_latest_generation() {
    let mut project = SearchFixture::new();
    for index in 0..20 {
        project.write(
            &format!("src/item_{index:02}.rs"),
            "alpha_token\nbeta_token\n",
        );
    }
    project.app.world_mut().trigger(ExplorerSearchRunRequest {
        entity: project.view,
        generation: 1,
        query: "alpha_token".to_string(),
        regex: false,
        case_sensitive: false,
        whole_word: false,
    });
    project.app.world_mut().flush();
    project.app.world_mut().trigger(ExplorerSearchRunRequest {
        entity: project.view,
        generation: 2,
        query: "beta_token".to_string(),
        regex: false,
        case_sensitive: false,
        whole_word: false,
    });
    let completed = project.wait_completed();
    assert_eq!(completed.generation, 2);
    assert_eq!(completed.query, "beta_token");
    assert_eq!(completed.files.len(), 20);
    for _ in 0..20 {
        project.app.update();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(
        project
            .app
            .world()
            .resource::<CapturedResults>()
            .0
            .is_empty()
    );
}
