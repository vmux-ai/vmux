use super::super::PaletteContributionRows;
use super::super::dispatch::PaletteDispatchPlugin;
use super::files::PaletteFileCompletions;
use super::matching::PaletteSearchInput;
use super::mode::{
    OpenSpecModeFn, PaletteOpenSpec, PaletteQuery, QueryOpensAtEndFn, QueryOpensTypedUrlFn,
};
use super::*;
use crate::CommandPaletteSurface;
use bevy_app::App;
use bevy_ecs::prelude::{On, Query, ResMut, Resource};
use vmux_api::BuiltinIcon;
use vmux_api::command_bar::{
    AgentModels, AgentModes, CommandBarCommandEntry, CommandBarOpenEvent, CommandBarPage,
    CommandBarPicker, CommandBarPromptContext, CommandPaletteSubmitRequest, HistoryEntry, OpenId,
    OpenRequest, PathEntry, SearchEngine,
};
use vmux_api::open_target::OpenTarget;
use vmux_api::protocol::AcpModeOption;
use vmux_api::session::ModelOptionEntry;
use vmux_api::space::ProjectRow;
use vmux_cef::prelude::BinIpcEventRawChannel;

struct RowsFixture;

impl RowsFixture {
    fn engine(id: &str) -> SearchEngine {
        SearchEngine {
            id: id.to_string(),
            name: id.to_string(),
            hosts: vec![format!("{id}.example")],
            query_url: format!("https://{id}.example/?q={{query}}"),
        }
    }

    fn sample_pages() -> Vec<CommandBarPage> {
        vec![
            CommandBarPage {
                url: "vmux://settings/".into(),
                title: "Settings".into(),
                keywords: vec!["preferences".into()],
                icon: PageIcon::Builtin(BuiltinIcon::Settings),
                shortcut: String::new(),
                prompt_target: false,
                startup: false,
                ..Default::default()
            },
            CommandBarPage {
                url: "vmux://spaces/".into(),
                title: "Spaces".into(),
                keywords: vec!["space".into()],
                icon: PageIcon::Builtin(BuiltinIcon::Planet),
                shortcut: String::new(),
                prompt_target: false,
                startup: false,
                ..Default::default()
            },
            CommandBarPage {
                url: "vmux://history/".into(),
                title: "History".into(),
                keywords: vec!["recent".into()],
                icon: PageIcon::Builtin(BuiltinIcon::Clock),
                shortcut: "\u{2318}Y".into(),
                prompt_target: false,
                startup: false,
                ..Default::default()
            },
            CommandBarPage {
                url: "vmux://sessions/vibe/".into(),
                title: "Vibe".into(),
                keywords: vec!["vibe".into(), "agent".into()],
                icon: PageIcon::None,
                shortcut: String::new(),
                prompt_target: true,
                startup: false,
                ..Default::default()
            },
        ]
    }

    fn sample_open() -> PaletteOpen {
        PaletteOpen(CommandBarOpenEvent {
            pages: vec![
                CommandBarPage {
                    url: "vmux://settings/".into(),
                    title: "Settings".into(),
                    keywords: vec!["preferences".into()],
                    icon: PageIcon::None,
                    shortcut: String::new(),
                    prompt_target: false,
                    startup: false,
                    ..Default::default()
                },
                CommandBarPage {
                    url: "vmux://sessions/?agent=vibe".into(),
                    title: "Vibe".into(),
                    keywords: vec!["vibe".into()],
                    icon: PageIcon::None,
                    shortcut: String::new(),
                    prompt_target: true,
                    startup: false,
                    ..Default::default()
                },
                CommandBarPage {
                    url: "vmux://sessions/?agent=codex".into(),
                    title: "Codex".into(),
                    keywords: vec!["codex".into()],
                    icon: PageIcon::Favicon("https://example.com/codex.png".into()),
                    shortcut: String::new(),
                    prompt_target: true,
                    startup: false,
                    ..Default::default()
                },
            ],
            commands: vec![CommandBarCommandEntry {
                id: "close_tab".into(),
                name: "Close Tab".into(),
                shortcut: String::new(),
            }],
            search_engines: vec![Self::engine("google")],
            ..CommandBarOpenEvent::default()
        })
    }

    fn hits(paths: &[&str]) -> Vec<PathEntry> {
        paths
            .iter()
            .map(|path| PathEntry {
                name: (*path).to_string(),
                is_dir: false,
                full_path: format!("/root/{path}"),
                project: "root".to_string(),
            })
            .collect()
    }
}

#[test]
fn slash_token_is_a_bare_name_and_never_a_path() {
    assert_eq!(PaletteQuery("/resume").slash_token(), Some(("resume", "")));
    assert_eq!(
        PaletteQuery("/resume yesterday").slash_token(),
        Some(("resume", "yesterday"))
    );
    assert_eq!(PaletteQuery("  /model").slash_token(), Some(("model", "")));
    assert_eq!(PaletteQuery("/Users/jun/notes.md").slash_token(), None);
    assert_eq!(PaletteQuery("/").slash_token(), None);
    assert_eq!(PaletteQuery("resume").slash_token(), None);
}

#[test]
fn prompt_rejects_navigation_and_commands() {
    assert!(bool::from(PaletteQuery("fix the failing test")));
    assert!(bool::from(PaletteQuery("codex")));
    for query in [
        "https://example.com",
        "example.com",
        "vmux://settings/",
        "/tmp/file",
        "~/project",
        "./src",
        "../repo",
        "> close tab",
        "@main.rs",
    ] {
        assert!(!bool::from(PaletteQuery(query)), "{query}");
    }
}

#[test]
fn typed_url_open_requires_in_place_without_navigation() {
    assert!(QueryOpensTypedUrlFn::from(PaletteQuery(
        "https://example.com"
    ))(Some(OpenTarget::InPlace), false));
    assert!(!QueryOpensTypedUrlFn::from(PaletteQuery(
        "https://example.com"
    ))(Some(OpenTarget::InPlace), true));
    assert!(!QueryOpensTypedUrlFn::from(PaletteQuery("> close"))(
        Some(OpenTarget::InPlace),
        false
    ));
    assert!(!QueryOpensTypedUrlFn::from(PaletteQuery("@main.rs"))(
        Some(OpenTarget::InPlace),
        false
    ));
}

#[test]
fn web_rows_project_synchronous_builtin_icons() {
    let search = PaletteRow::from(("question".to_string(), false)).display;
    let url = PaletteRow::from(("example.com".to_string(), true)).display;
    let engine = PaletteRow::from((&RowsFixture::engine("google"), "question")).display;

    assert_eq!(search.icon, PageIcon::Builtin(BuiltinIcon::Search));
    assert_eq!(url.icon, PageIcon::Builtin(BuiltinIcon::Globe));
    assert_eq!(engine.icon, PageIcon::Builtin(BuiltinIcon::Globe));
}

#[test]
fn spaces_query_includes_spaces_page_and_command() {
    let commands = vec![CommandBarCommandEntry {
        id: "space_open".to_string(),
        name: "Spaces".to_string(),
        shortcut: "<leader> s".to_string(),
    }];
    let pages = RowsFixture::sample_pages();
    let results = PaletteSearchInput {
        tabs: &[],
        commands: &commands,
        pages: &pages,
        history: &[],
    }
    .search_rows("spaces");
    assert!(
        results
            .iter()
            .any(|row| { row.kind == PaletteRowKind::Page && row.display.url == "vmux://spaces/" })
    );
    assert!(
        results
            .iter()
            .any(|row| { row.kind == PaletteRowKind::Command && row.command_id == "space_open" })
    );
}

#[test]
fn page_matched_by_keyword_and_sorted_alphabetically() {
    let pages = RowsFixture::sample_pages();
    let search = PaletteSearchInput {
        tabs: &[],
        commands: &[],
        pages: &pages,
        history: &[],
    };
    let by_keyword = search.search_rows("preferences");
    assert!(
        by_keyword.iter().any(|row| {
            row.kind == PaletteRowKind::Page && row.display.url == "vmux://settings/"
        })
    );

    let all = search.search_rows("");
    let urls: Vec<&str> = all
        .iter()
        .filter(|row| row.kind == PaletteRowKind::Page)
        .map(|row| row.display.url.as_str())
        .collect();
    assert_eq!(
        urls,
        [
            "vmux://history/",
            "vmux://sessions/vibe/",
            "vmux://settings/",
            "vmux://spaces/",
        ]
    );
}

#[test]
fn command_prefix_excludes_pages_and_file_history_hidden_without_at_prefix() {
    let pages = RowsFixture::sample_pages();
    let commands_only = PaletteSearchInput {
        tabs: &[],
        commands: &[],
        pages: &pages,
        history: &[],
    }
    .search_rows("> set");
    assert!(
        commands_only
            .iter()
            .all(|row| row.kind != PaletteRowKind::Page)
    );

    let history = [
        HistoryEntry {
            url_entity_bits: 1,
            url: "file:///work/main.rs".into(),
            title: "main.rs".into(),
            favicon_url: String::new(),
            visit_created_at: 1,
            visit_count: 1,
            last_visited_at: 1,
        },
        HistoryEntry {
            url_entity_bits: 2,
            url: "https://example.com/main".into(),
            title: "Main".into(),
            favicon_url: String::new(),
            visit_created_at: 1,
            visit_count: 1,
            last_visited_at: 1,
        },
    ];
    let results = PaletteSearchInput {
        tabs: &[],
        commands: &[],
        pages: &pages,
        history: &history,
    }
    .search_rows("main");
    assert!(results.iter().all(|row| {
        !(row.kind == PaletteRowKind::History && row.display.url.starts_with("file://"))
    }));
    assert!(results.iter().any(|row| {
        row.kind == PaletteRowKind::History && row.display.url == "https://example.com/main"
    }));
}

#[test]
fn file_completion_ordering_dedup_partial_and_more_matches() {
    let hits = RowsFixture::hits(&["src/settings.rs"]);
    let cmd = PaletteRow::from(&CommandBarCommandEntry {
        id: "settings".to_string(),
        name: "Settings".to_string(),
        shortcut: String::new(),
    });

    let by_name =
        PaletteFileCompletions(&hits).merge_rows("@settings", false, hits.len(), vec![cmd.clone()]);
    assert_eq!(by_name[0].kind, PaletteRowKind::Command);
    assert_eq!(by_name[1].kind, PaletteRowKind::File);

    let by_path = PaletteFileCompletions(&hits).merge_rows("@~/src", false, hits.len(), vec![cmd]);
    assert_eq!(by_path[0].kind, PaletteRowKind::File);
    assert_eq!(by_path[1].kind, PaletteRowKind::Command);

    let dedup = PaletteFileCompletions(&hits).merge_rows(
        "@~/src",
        false,
        hits.len(),
        vec![PaletteRow::from(&HistoryEntry {
            url_entity_bits: 1,
            url: "file:///root/src/settings.rs".into(),
            title: "settings.rs".into(),
            favicon_url: String::new(),
            visit_created_at: 1,
            visit_count: 1,
            last_visited_at: 1,
        })],
    );
    assert_eq!(dedup.len(), 1);
    assert_eq!(dedup[0].kind, PaletteRowKind::File);

    let partial = PaletteFileCompletions(&hits).merge_rows("@settings", true, 14, vec![]);
    assert_eq!(partial.len(), 3);
    assert_eq!(partial[1].kind, PaletteRowKind::Disabled);
    assert_eq!(partial[1].display.leading, "!");
    assert_eq!(partial[2].kind, PaletteRowKind::Disabled);
    assert_eq!(partial[2].display.leading, "+");
}

#[test]
fn only_at_prefixed_queries_reach_file_search() {
    for query in ["handler", "mobile main", "/root/src", "file://~/x"] {
        assert_eq!(
            PaletteQuery(query).parse_completion_query(),
            None,
            "{query}"
        );
    }
    assert_eq!(
        PaletteQuery("@main.rs").parse_completion_query().as_deref(),
        Some("main.rs")
    );
    assert_eq!(
        PaletteQuery("@file://~/x")
            .parse_completion_query()
            .as_deref(),
        Some("~/x")
    );
    assert_eq!(
        PaletteQuery("@").parse_completion_query().as_deref(),
        Some("")
    );
}

#[test]
fn asserted_picker_outranks_typed_prefixes_and_seeded_prefix_opens_at_end() {
    let asserted = CommandBarPicker::new("test.encoding-reopen");
    let open = PaletteOpen(CommandBarOpenEvent {
        picker: Some(asserted.clone()),
        ..Default::default()
    });
    for typed in [">", ":", "~/etc", "example.com", "how do i", ""] {
        assert_eq!(
            OpenSpecModeFn::from(PaletteOpenSpec(&open.0))(typed),
            PaletteMode::Picking(asserted.clone())
        );
    }
    for seed in [":", ">", "/", "@"] {
        assert!(QueryOpensAtEndFn::from(PaletteQuery(seed))(None));
    }
    for seed in ["https://example.com", "", ":w"] {
        assert!(!QueryOpensAtEndFn::from(PaletteQuery(seed))(None));
    }
}

#[test]
fn highlighted_file_beats_guessed_url_but_not_explicit_scheme_or_directory() {
    #[derive(Resource, Default)]
    struct Opens(Vec<OpenRequest>);

    let file = PaletteRow::from(&PathEntry {
        name: "ts/packages/csp/src".into(),
        is_dir: false,
        full_path: "/repo/ts/packages/csp/src/index.ts".into(),
        project: "dashboard".into(),
    });
    let dir = PaletteRow::from(&PathEntry {
        name: String::new(),
        is_dir: true,
        full_path: "/repo/example.com".into(),
        project: "dashboard".into(),
    });
    for (row, query, expected) in [
        (
            file.clone(),
            "index.ts",
            "file:///repo/ts/packages/csp/src/index.ts",
        ),
        (
            file.clone(),
            " Index.TS ",
            "file:///repo/ts/packages/csp/src/index.ts",
        ),
        (file, "https://index.ts", "https://index.ts"),
        (dir, "example.com", "example.com"),
    ] {
        let mut app = App::new();
        app.init_resource::<BinIpcEventRawChannel>()
            .init_resource::<Opens>()
            .add_plugins(PaletteDispatchPlugin)
            .add_observer(
                |trigger: On<vmux_ecs::UiEvent<OpenRequest>>,
                 mut opens: ResMut<Opens>,
                 _q: Query<()>| {
                    opens.0.push(trigger.event().payload.clone());
                },
            );
        let open_id = OpenId(1);
        let page = app
            .world_mut()
            .spawn((
                PaletteOpen(CommandBarOpenEvent {
                    open_id,
                    target: Some(OpenTarget::InPlace),
                    ..Default::default()
                }),
                PaletteDraftInput {
                    open_id,
                    query: query.into(),
                    ..Default::default()
                },
                PaletteSnapshot {
                    open_id,
                    ..Default::default()
                },
                PaletteRowsSnapshot {
                    items: vec![row],
                    ..Default::default()
                },
                PaletteContributionRows::default(),
            ))
            .id();
        app.world_mut().trigger(vmux_ecs::UiEvent {
            page,
            payload: CommandPaletteSubmitRequest { open_id },
        });
        app.world_mut().flush();
        let opens = &app.world().resource::<Opens>().0;
        assert_eq!(opens.len(), 1, "{query}");
        assert_eq!(opens[0].value, expected, "{query}");
    }
}

#[test]
fn composer_projects_targeted_agent_models_modes_and_working_directory() {
    let mut opened = RowsFixture::sample_open();
    opened.0.agent_models = vec![AgentModels {
        agent_key: "vibe".into(),
        url: "vmux://sessions/?agent=vibe".into(),
        selected: "big".into(),
        models: vec![
            ModelOptionEntry {
                id: "big".into(),
                name: "Big".into(),
                ..Default::default()
            },
            ModelOptionEntry {
                id: "small".into(),
                name: "Small".into(),
                ..Default::default()
            },
        ],
    }];
    opened.0.agent_modes = vec![AgentModes {
        agent_key: "vibe".into(),
        url: "vmux://sessions/?agent=vibe/".into(),
        selected: "agent".into(),
        modes: vec![AcpModeOption {
            id: "agent".into(),
            name: "Agent".into(),
            description: None,
        }],
    }];
    opened.0.prompt_context = CommandBarPromptContext {
        cwd: "/work/one/src".into(),
        workspace_name: "scratch".into(),
        projects: vec![
            ProjectRow {
                path: "/work/one".into(),
                label: "one".into(),
                is_active: false,
                ..Default::default()
            },
            ProjectRow {
                path: "/work/two".into(),
                label: "two".into(),
                is_active: true,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let draft = PaletteDraftInput {
        surface: CommandPaletteSurface::Start,
        query: "fix it".into(),
        ..Default::default()
    };
    let rows = PaletteRowsSnapshot::from((
        &opened,
        &draft,
        &PaletteSnapshot::default(),
        draft.query.as_str(),
    ));
    let (projection, composer) =
        <(CommandPaletteProjection, CommandPaletteComposer)>::from(PaletteProjectionInput {
            items: &rows.items,
            prompt_targets: &rows.prompt_targets,
            default_target: rows.default_target.as_ref(),
            ghost: &rows.ghost,
            start_prompt_mode: rows.start_prompt_mode,
            numbered: rows.numbered,
            mode: &rows.mode,
            state: &opened.0,
            query: &draft.query,
            selected: draft.selected,
            navigating: draft.navigating,
            surface: draft.surface,
        });
    assert_eq!(composer.model_name, "Big");
    assert_eq!(composer.permission_current_id, "agent");
    assert_eq!(composer.project, "/work/one");
    assert_eq!(composer.workspace_label, "one");
    assert_eq!(projection.accent_agent.as_deref(), Some("vibe"));
    assert_eq!(composer.agents.len(), 2);
}

#[test]
fn start_surface_stays_empty_until_typed_and_leads_with_selected_agent_for_prose() {
    let mut opened = RowsFixture::sample_open();
    opened.0.pages.push(CommandBarPage {
        url: "vmux://start/".into(),
        startup: true,
        ..Default::default()
    });
    let resting_draft = PaletteDraftInput {
        surface: CommandPaletteSurface::Start,
        ..Default::default()
    };
    let resting =
        PaletteRowsSnapshot::from((&opened, &resting_draft, &PaletteSnapshot::default(), ""));
    assert!(resting.items.is_empty());

    let prose_draft = PaletteDraftInput {
        surface: CommandPaletteSurface::Start,
        query: "fix the failing test".into(),
        target_url: "vmux://sessions/?agent=codex".into(),
        ..Default::default()
    };
    let prose = PaletteRowsSnapshot::from((
        &opened,
        &prose_draft,
        &PaletteSnapshot::default(),
        prose_draft.query.as_str(),
    ));
    assert_eq!(
        Option::<&str>::from(&prose.items[0]),
        Some("vmux://sessions/?agent=codex")
    );
    assert_eq!(prose.items[0].display.title, "Ask Codex");
}

#[test]
fn offline_space_prefers_local_provider_and_projects_health_metadata() {
    let mut opened = RowsFixture::sample_open();
    opened.0.pages.push(CommandBarPage {
        url: "vmux://sessions/inbox?agent=ollama".into(),
        title: "Ollama".into(),
        keywords: vec!["ollama".into(), "local".into()],
        prompt_target: true,
        is_local: true,
        health: ProviderHealth::Healthy,
        detail: "2 models · 127.0.0.1:11434".into(),
        ..Default::default()
    });
    opened.0.prompt_context.space_id = "space-1".into();
    opened.0.prompt_context.offline_only = true;
    let draft = PaletteDraftInput {
        surface: CommandPaletteSurface::Start,
        target_url: "vmux://sessions/?agent=codex".into(),
        ..Default::default()
    };
    let rows = PaletteRowsSnapshot::from((&opened, &draft, &PaletteSnapshot::default(), ""));
    let (_, composer) =
        <(CommandPaletteProjection, CommandPaletteComposer)>::from(PaletteProjectionInput {
            items: &rows.items,
            prompt_targets: &rows.prompt_targets,
            default_target: rows.default_target.as_ref(),
            ghost: &rows.ghost,
            start_prompt_mode: rows.start_prompt_mode,
            numbered: rows.numbered,
            mode: &rows.mode,
            state: &opened.0,
            query: &draft.query,
            selected: draft.selected,
            navigating: draft.navigating,
            surface: draft.surface,
        });
    assert!(composer.offline_only);
    assert_eq!(composer.space_id, "space-1");
    assert_eq!(composer.agent_url, "vmux://sessions/inbox?agent=ollama");
    let ollama = composer
        .agents
        .iter()
        .find(|agent| agent.title == "Ollama")
        .expect("ollama agent projected");
    assert!(ollama.is_local);
    assert_eq!(ollama.health, ProviderHealth::Healthy);
    assert_eq!(ollama.detail, "2 models · 127.0.0.1:11434");
}
