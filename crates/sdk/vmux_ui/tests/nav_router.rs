use std::collections::{BTreeMap, BTreeSet};

use bevy_app::App;
use bevy_ecs::prelude::*;
use vmux_ui::{
    NavRouteState, NavigateBackRequest, NavigateForwardRequest, NavigateRequest, RouteChanged,
    RouteMatch, RouteMatchError, RouteMatchInput, RouteOutletStatus, RoutePattern,
    RoutePreloadRequest, RoutePreloaded, RouteSegment, RouterPlugin,
};

#[test]
fn route_pattern_parses_static_param_and_wildcard_segments() {
    let cases: &[(&str, Vec<RouteSegment>)] = &[
        ("/", vec![]),
        (
            "/settings/profile",
            vec![
                RouteSegment::Static("settings".into()),
                RouteSegment::Static("profile".into()),
            ],
        ),
        (
            "/users/:id/posts/*slug",
            vec![
                RouteSegment::Static("users".into()),
                RouteSegment::Param("id".into()),
                RouteSegment::Static("posts".into()),
                RouteSegment::Wildcard("slug".into()),
            ],
        ),
        (
            "docs/*rest/",
            vec![
                RouteSegment::Static("docs".into()),
                RouteSegment::Wildcard("rest".into()),
            ],
        ),
    ];

    for (raw, expected) in cases {
        let pattern = RoutePattern::try_from(*raw).expect("valid route pattern");
        assert_eq!(pattern.segments, *expected, "pattern={raw}");
    }
}

#[test]
fn route_match_extracts_static_params_wildcards_queries_and_percent_decoding() {
    type ExpectedCase<'a> = (
        &'a str,
        &'a str,
        &'a str,
        &'a [(&'a str, &'a str)],
        &'a [(&'a str, &'a str)],
    );

    let cases: &[ExpectedCase<'_>] = &[
        ("/", "/", "/", &[], &[]),
        (
            "/settings/profile",
            "/settings/profile/",
            "/settings/profile",
            &[],
            &[],
        ),
        (
            "/users/:id/posts/:post_id",
            "/users/42/posts/hello%20world?tab=activity&sort=asc#top",
            "/users/42/posts/hello%20world",
            &[("id", "42"), ("post_id", "hello world")],
            &[("tab", "activity"), ("sort", "asc")],
        ),
        (
            "/users/:id/posts/*slug",
            "/users/ada+lovelace/posts/2026/04/rust%2Fecs?q=hello+world&lang=%E6%97%A5%E6%9C%AC%E8%AA%9E&draft",
            "/users/ada+lovelace/posts/2026/04/rust%2Fecs",
            &[("id", "ada+lovelace"), ("slug", "2026/04/rust/ecs")],
            &[("draft", ""), ("lang", "日本語"), ("q", "hello world")],
        ),
        (
            "/files/*path",
            "/files/a%20b/c%2Bd.txt",
            "/files/a%20b/c%2Bd.txt",
            &[("path", "a b/c+d.txt")],
            &[],
        ),
    ];

    for (pattern, url, expected_path, expected_params, expected_query) in cases {
        let matched =
            RouteMatch::try_from(RouteMatchInput { pattern, url }).expect("route should match");
        let tuple_matched = RouteMatch::try_from((*pattern, *url)).expect("tuple should match");
        assert_eq!(matched, tuple_matched, "pattern={pattern} url={url}");
        assert_eq!(matched.path, *expected_path, "pattern={pattern} url={url}");

        let expected_param_map: BTreeMap<String, String> = expected_params
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        let expected_query_map: BTreeMap<String, String> = expected_query
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        assert_eq!(matched.params, expected_param_map, "pattern={pattern}");
        assert_eq!(matched.query, expected_query_map, "pattern={pattern}");
    }
}

#[test]
fn route_match_rejects_invalid_patterns_mismatches_and_bad_percent_encoding() {
    let cases: &[(&str, &str, RouteMatchError)] = &[
        ("", "/users", RouteMatchError::EmptyPattern),
        (
            "/users/:",
            "/users/42",
            RouteMatchError::InvalidSegment(":".into()),
        ),
        (
            "/files/*",
            "/files/readme",
            RouteMatchError::InvalidSegment("*".into()),
        ),
        (
            "/users/:id/posts/:id",
            "/users/1/posts/2",
            RouteMatchError::InvalidSegment(":id".into()),
        ),
        (
            "/files/*path/edit",
            "/files/a/b/edit",
            RouteMatchError::WildcardNotTrailing("*path".into()),
        ),
        (
            "/users/:id",
            "/posts/42",
            RouteMatchError::SegmentMismatch {
                expected: "users".into(),
                actual: "posts".into(),
            },
        ),
        (
            "/users/:id",
            "/users",
            RouteMatchError::LengthMismatch {
                expected: 2,
                actual: 1,
            },
        ),
        (
            "/users/:id",
            "/users/42/extra",
            RouteMatchError::LengthMismatch {
                expected: 2,
                actual: 3,
            },
        ),
        (
            "/files/*path",
            "/files",
            RouteMatchError::LengthMismatch {
                expected: 2,
                actual: 1,
            },
        ),
        (
            "/users/:id",
            "/users/bad%2",
            RouteMatchError::InvalidPercentEncoding("bad%2".into()),
        ),
        (
            "/users/:id",
            "/users/bad%ZZ",
            RouteMatchError::InvalidPercentEncoding("bad%ZZ".into()),
        ),
        (
            "/users/:id",
            "/users/42?q=%FF",
            RouteMatchError::InvalidPercentEncoding("%FF".into()),
        ),
    ];

    for (pattern, url, expected_error) in cases {
        let error = RouteMatch::try_from(RouteMatchInput { pattern, url })
            .expect_err("route match should fail");
        assert_eq!(error, *expected_error, "pattern={pattern} url={url}");
        assert!(!error.to_string().is_empty());
    }
}

fn read_route_changed(app: &mut App) -> Vec<RouteChanged> {
    let mut reader = app
        .world_mut()
        .resource_mut::<Messages<RouteChanged>>()
        .get_cursor();
    let messages = app.world().resource::<Messages<RouteChanged>>();
    reader.read(messages).cloned().collect()
}

fn read_route_preloaded(app: &mut App) -> Vec<RoutePreloaded> {
    let mut reader = app
        .world_mut()
        .resource_mut::<Messages<RoutePreloaded>>()
        .get_cursor();
    let messages = app.world().resource::<Messages<RoutePreloaded>>();
    reader.read(messages).cloned().collect()
}

#[test]
fn router_plugin_manages_navigation_history_truncation_and_back_forward() {
    let mut app = App::new();
    app.add_plugins(RouterPlugin);
    let router = app.world_mut().spawn(NavRouteState::default()).id();

    app.world_mut().write_message(NavigateRequest {
        router,
        path: "/projects".into(),
    });
    app.update();

    let state = app.world().get::<NavRouteState>(router).expect("state");
    assert_eq!(state.active_path, "/projects");
    assert_eq!(state.history, vec!["/", "/projects"]);
    assert_eq!(state.history_index, 1);
    assert_eq!(state.status, RouteOutletStatus::Ready);
    assert_eq!(
        read_route_changed(&mut app),
        vec![RouteChanged {
            router,
            previous: "/".into(),
            current: "/projects".into(),
        }]
    );

    app.world_mut().write_message(NavigateRequest {
        router,
        path: "/projects".into(),
    });
    app.update();
    assert_eq!(
        app.world()
            .get::<NavRouteState>(router)
            .expect("state")
            .history,
        vec!["/", "/projects"]
    );

    app.world_mut().write_message(NavigateRequest {
        router,
        path: "/projects/vmux".into(),
    });
    app.update();
    app.world_mut()
        .write_message(NavigateBackRequest { router });
    app.update();

    let after_back = app.world().get::<NavRouteState>(router).expect("state");
    assert_eq!(after_back.active_path, "/projects");
    assert_eq!(after_back.history_index, 1);
    assert_eq!(after_back.history, vec!["/", "/projects", "/projects/vmux"]);

    app.world_mut()
        .write_message(NavigateForwardRequest { router });
    app.update();
    let after_forward = app.world().get::<NavRouteState>(router).expect("state");
    assert_eq!(after_forward.active_path, "/projects/vmux");
    assert_eq!(after_forward.history_index, 2);

    app.world_mut()
        .write_message(NavigateForwardRequest { router });
    app.update();
    assert_eq!(
        app.world()
            .get::<NavRouteState>(router)
            .expect("state")
            .history_index,
        2
    );

    app.world_mut()
        .write_message(NavigateBackRequest { router });
    app.update();
    app.world_mut().write_message(NavigateRequest {
        router,
        path: "/settings".into(),
    });
    app.update();

    let truncated = app.world().get::<NavRouteState>(router).expect("state");
    assert_eq!(truncated.active_path, "/settings");
    assert_eq!(truncated.history, vec!["/", "/projects", "/settings"]);
    assert_eq!(truncated.history_index, 2);

    app.world_mut()
        .write_message(NavigateBackRequest { router });
    app.world_mut()
        .write_message(NavigateBackRequest { router });
    app.world_mut()
        .write_message(NavigateBackRequest { router });
    app.update();
    let at_root = app.world().get::<NavRouteState>(router).expect("state");
    assert_eq!(at_root.active_path, "/");
    assert_eq!(at_root.history_index, 0);
}

#[test]
fn router_plugin_deduplicates_hover_preload_and_isolates_routers() {
    let mut app = App::new();
    app.add_plugins(RouterPlugin);
    let primary = app.world_mut().spawn(NavRouteState::default()).id();
    let secondary = app.world_mut().spawn(NavRouteState::default()).id();
    let missing = app.world_mut().spawn_empty().id();
    app.world_mut().despawn(missing);

    app.world_mut().write_message(RoutePreloadRequest {
        router: primary,
        path: "/users/42".into(),
    });
    app.world_mut().write_message(RoutePreloadRequest {
        router: primary,
        path: "/users/42".into(),
    });
    app.world_mut().write_message(RoutePreloadRequest {
        router: missing,
        path: "/ignored".into(),
    });
    app.update();

    assert_eq!(
        read_route_preloaded(&mut app),
        vec![RoutePreloaded {
            router: primary,
            path: "/users/42".into(),
        }]
    );

    app.world_mut().write_message(RoutePreloadRequest {
        router: primary,
        path: "/users/42".into(),
    });
    app.world_mut().write_message(RoutePreloadRequest {
        router: primary,
        path: "/settings".into(),
    });
    app.world_mut().write_message(RoutePreloadRequest {
        router: secondary,
        path: "/users/42".into(),
    });
    app.update();

    let primary_state = app.world().get::<NavRouteState>(primary).expect("primary");
    let secondary_state = app
        .world()
        .get::<NavRouteState>(secondary)
        .expect("secondary");
    assert_eq!(
        primary_state.preloaded,
        BTreeSet::from(["/settings".to_string(), "/users/42".to_string()])
    );
    assert_eq!(
        secondary_state.preloaded,
        BTreeSet::from(["/users/42".to_string()])
    );

    let preloaded_events = read_route_preloaded(&mut app);
    assert!(preloaded_events.contains(&RoutePreloaded {
        router: primary,
        path: "/settings".into(),
    }));
    assert!(preloaded_events.contains(&RoutePreloaded {
        router: secondary,
        path: "/users/42".into(),
    }));
    assert_eq!(
        preloaded_events
            .iter()
            .filter(|event| event.router == primary && event.path == "/users/42")
            .count(),
        1
    );
}

#[cfg(feature = "dioxus")]
mod dioxus_components {
    use dioxus::core::{AttributeValue, Event, Mutation, VirtualDom};
    use dioxus::prelude::*;
    use dioxus_html::{
        EventData, SerializedFocusData, SerializedHtmlEventConverter, SerializedMouseData,
    };
    use vmux_ui::{NavLink, Outlet, RouteOutletStatus};

    #[component]
    fn NestedReadyOutletFixture() -> Element {
        rsx! {
            section { "data-layout-shell": "",
                Outlet {
                    status: RouteOutletStatus::Ready,
                    article { "data-child-page": "", "Nested child body" }
                }
            }
        }
    }

    #[component]
    fn DefaultLoadingOutletFixture() -> Element {
        rsx! {
            Outlet {
                status: RouteOutletStatus::Loading,
            }
        }
    }

    #[component]
    fn CustomLoadingOutletFixture() -> Element {
        rsx! {
            Outlet {
                status: RouteOutletStatus::Loading,
                fallback_loading: Some(rsx! {
                    div { "data-custom-skeleton": "", "Skeleton placeholder" }
                }),
            }
        }
    }

    #[component]
    fn DefaultNotFoundOutletFixture() -> Element {
        rsx! {
            Outlet {
                status: RouteOutletStatus::NotFound,
            }
        }
    }

    #[component]
    fn CustomNotFoundOutletFixture() -> Element {
        rsx! {
            Outlet {
                status: RouteOutletStatus::NotFound,
                fallback_not_found: Some(rsx! {
                    div { "data-custom-not-found": "", "Missing route view" }
                }),
            }
        }
    }

    #[component]
    fn ErrorOutletFixture() -> Element {
        rsx! {
            Outlet {
                status: RouteOutletStatus::Error("Backend request failed".into()),
            }
        }
    }

    #[component]
    fn NavLinkFixture() -> Element {
        let mut navigated = use_signal(Vec::<String>::new);
        let mut preloaded = use_signal(Vec::<String>::new);
        rsx! {
            nav {
                NavLink {
                    to: "/projects".to_string(),
                    active: true,
                    preload_on_hover: true,
                    on_navigate: move |path| navigated.write().push(path),
                    on_preload: move |path| preloaded.write().push(path),
                    "Projects"
                }
                NavLink {
                    to: "/settings".to_string(),
                    active: false,
                    preload_on_hover: false,
                    on_navigate: move |path| navigated.write().push(path),
                    on_preload: move |path| preloaded.write().push(path),
                    "Settings"
                }
            }
            div { "navigated={navigated.read().join(\",\")}" }
            div { "preloaded={preloaded.read().join(\",\")}" }
        }
    }

    #[test]
    fn outlet_renders_ready_loading_skeleton_not_found_and_error_states() {
        let mut ready_dom = VirtualDom::new(NestedReadyOutletFixture);
        ready_dom.rebuild_in_place();
        let ready_html = dioxus_ssr::render(&ready_dom);
        assert!(ready_html.contains("data-layout-shell"), "{ready_html}");
        assert!(
            ready_html.contains("data-vmux-outlet=\"ready\""),
            "{ready_html}"
        );
        assert!(ready_html.contains("Nested child body"), "{ready_html}");

        let mut loading_dom = VirtualDom::new(DefaultLoadingOutletFixture);
        loading_dom.rebuild_in_place();
        let loading_html = dioxus_ssr::render(&loading_dom);
        assert!(
            loading_html.contains("data-vmux-outlet=\"loading\""),
            "{loading_html}"
        );
        assert!(
            loading_html.contains("aria-busy=\"true\""),
            "{loading_html}"
        );
        assert!(
            loading_html.contains("data-vmux-skeleton-rows"),
            "{loading_html}"
        );
        assert!(!loading_html.contains("Loading"), "{loading_html}");
        assert!(!loading_html.contains(">loading"), "{loading_html}");

        let mut custom_loading_dom = VirtualDom::new(CustomLoadingOutletFixture);
        custom_loading_dom.rebuild_in_place();
        let custom_loading_html = dioxus_ssr::render(&custom_loading_dom);
        assert!(
            custom_loading_html.contains("data-custom-skeleton"),
            "{custom_loading_html}"
        );

        let mut not_found_dom = VirtualDom::new(DefaultNotFoundOutletFixture);
        not_found_dom.rebuild_in_place();
        let not_found_html = dioxus_ssr::render(&not_found_dom);
        assert!(
            not_found_html.contains("data-vmux-outlet=\"not-found\""),
            "{not_found_html}"
        );
        assert!(
            not_found_html.contains("data-vmux-empty-state"),
            "{not_found_html}"
        );

        let mut custom_not_found_dom = VirtualDom::new(CustomNotFoundOutletFixture);
        custom_not_found_dom.rebuild_in_place();
        let custom_not_found_html = dioxus_ssr::render(&custom_not_found_dom);
        assert!(
            custom_not_found_html.contains("Missing route view"),
            "{custom_not_found_html}"
        );

        let mut error_dom = VirtualDom::new(ErrorOutletFixture);
        error_dom.rebuild_in_place();
        let error_html = dioxus_ssr::render(&error_dom);
        assert!(
            error_html.contains("data-vmux-outlet=\"error\""),
            "{error_html}"
        );
        assert!(error_html.contains("role=\"alert\""), "{error_html}");
        assert!(
            error_html.contains("Backend request failed"),
            "{error_html}"
        );
    }

    #[test]
    fn nav_link_renders_aria_current_href_and_triggers_hover_focus_preload_and_click() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(NavLinkFixture);
        let rendered = dom.rebuild_to_vec();
        let initial_html = dioxus_ssr::render(&dom);
        assert!(
            initial_html.contains("href=\"/projects\""),
            "{initial_html}"
        );
        assert!(
            initial_html.contains("href=\"/settings\""),
            "{initial_html}"
        );
        assert_eq!(initial_html.matches("aria-current=\"page\"").count(), 1);

        let find_href_id = |target_href: &str| {
            rendered
                .edits
                .iter()
                .find_map(|edit| match edit {
                    Mutation::SetAttribute {
                        name,
                        value: AttributeValue::Text(text),
                        id,
                        ..
                    } if *name == "href" && text == target_href => Some(*id),
                    _ => None,
                })
                .expect("link element id for href")
        };
        let projects_id = find_href_id("/projects");
        let settings_id = find_href_id("/settings");

        let mouse = || {
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            )
        };
        let focus = || {
            Event::new(
                EventData::Focus(SerializedFocusData::default()).into_any(),
                true,
            )
        };

        dom.runtime()
            .handle_event("mouseenter", mouse(), projects_id);
        dom.runtime().handle_event("focus", focus(), projects_id);
        dom.runtime()
            .handle_event("mouseenter", mouse(), settings_id);
        dom.runtime().handle_event("focus", focus(), settings_id);
        dom.runtime().handle_event("click", mouse(), settings_id);
        dom.render_immediate_to_vec();

        let updated_html = dioxus_ssr::render(&dom);
        assert!(
            updated_html.contains("preloaded=/projects,/projects"),
            "{updated_html}"
        );
        assert!(
            updated_html.contains("navigated=/settings"),
            "{updated_html}"
        );
    }
}

#[cfg(feature = "tui")]
mod tui_nav {
    use bevy_app::App;
    use bevy_ecs::prelude::With;
    use dioxus::prelude::*;
    use vmux_ecs::UiSurface;
    use vmux_ui::primitives::{Column, Text};
    use vmux_ui::tui::{CellGrid, Palette, TuiPage, TuiPageMount, TuiPlugin, TuiSession};
    use vmux_ui::{NavLink, Outlet, RouteOutletStatus};

    #[component]
    fn TuiNavPage() -> Element {
        rsx! {
            Column {
                NavLink {
                    to: "/workspace".to_string(),
                    active: true,
                    preload_on_hover: true,
                    on_navigate: move |_| {},
                    Text { text: "Workspace".to_string() }
                }
                Outlet {
                    status: RouteOutletStatus::Ready,
                    Text { text: "TUI Ready Body".to_string() }
                }
                Outlet {
                    status: RouteOutletStatus::Loading,
                }
                Outlet {
                    status: RouteOutletStatus::Error("TUI Route Failure".into()),
                }
            }
        }
    }

    #[test]
    fn outlet_and_nav_link_render_in_tui_without_loading_text() {
        let mut app = App::new();
        app.add_plugins(TuiPlugin::headless(80, 24).with_palette(Palette::default()));
        app.world_mut().spawn((
            UiSurface::new("vmux://nav-tui/", "Nav", &[]),
            (TuiPage::default(), TuiPageMount(TuiNavPage as fn() -> _)),
        ));
        app.update();
        app.update();

        let world = app.world_mut();
        let grid = world
            .query_filtered::<&CellGrid, With<TuiSession>>()
            .single(world)
            .expect("tui session grid");
        let rendered = String::from(grid);
        assert!(rendered.contains("Workspace"), "tui:\n{rendered}");
        assert!(rendered.contains("TUI Ready Body"), "tui:\n{rendered}");
        assert!(rendered.contains("TUI Route Failure"), "tui:\n{rendered}");
        assert!(!rendered.contains("Loading"), "tui:\n{rendered}");
    }
}
