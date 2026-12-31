pub use vmux_contract::session::{
    AgentManagerRoute, Route, SETUP_URL, SessionManagerFilter, SessionManagerRoute, SessionRouteUrl,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AgentId, SessionId};

    #[test]
    fn setup_is_a_dedicated_route_without_collection_filters() {
        let url = String::from(SessionRouteUrl(&Route::Setup, "vmux"));
        assert_eq!(Route::try_from(url.as_str()).ok(), Some(Route::Setup));
        assert_eq!(Option::<String>::from(SessionManagerRoute(&url)), None);
        assert_eq!(
            Option::<String>::from(SessionManagerFilter(SessionManagerRoute(&url), "agent")),
            None
        );
        assert_eq!(
            Route::try_from("vmux://sessions/setup?agent=codex").ok(),
            None
        );
        assert_eq!(Route::try_from("vmux://sessions/setup#agent").ok(), None);
    }

    #[test]
    fn inbox_is_a_collection_and_canonicalization_preserves_filter_context() {
        assert_eq!(
            Route::try_from("vmux://sessions/inbox").ok(),
            Some(Route::Manager)
        );
        let url = Option::<String>::from(SessionManagerRoute(
            "vmux://sessions/?project=%2Fwork%2Fa&agent=codex",
        ))
        .unwrap();
        assert_eq!(url, "vmux://sessions/inbox?project=%2Fwork%2Fa&agent=codex");
        assert_eq!(
            Option::<String>::from(SessionManagerFilter(SessionManagerRoute(&url), "project"))
                .as_deref(),
            Some("/work/a")
        );
        assert_eq!(
            Option::<String>::from(SessionManagerFilter(SessionManagerRoute(&url), "agent"))
                .map(AgentId),
            Some(AgentId("codex".into()))
        );
    }

    #[test]
    fn project_session_links_round_trip_paths_and_activity_filters() {
        let path = "/work/a project/#draft+one";
        let url = format!(
            "{}?project=%2Fwork%2Fa+project%2F%23draft%2Bone&status=current",
            String::from(SessionRouteUrl(&Route::Manager, "vmux"))
        );
        assert_eq!(Route::try_from(url.as_str()).ok(), Some(Route::Manager));
        assert_eq!(
            Option::<String>::from(SessionManagerFilter(SessionManagerRoute(&url), "project"))
                .as_deref(),
            Some(path)
        );
        assert_eq!(
            Option::<String>::from(SessionManagerFilter(SessionManagerRoute(&url), "status"))
                .as_deref(),
            Some("current")
        );
        assert_eq!(
            Option::<String>::from(SessionManagerFilter(
                SessionManagerRoute("vmux://sessions/session-1?project=a"),
                "project",
            )),
            None
        );
    }

    #[test]
    fn parses_manager_and_session_routes() {
        assert_eq!(
            Route::try_from("vmux://sessions/").ok(),
            Some(Route::Manager)
        );
        assert_eq!(
            Route::try_from("vmux://sessions/01a0fc43-68f9-7121-a388-59e1891fdc41").ok(),
            Some(Route::Session(SessionId(
                "01a0fc43-68f9-7121-a388-59e1891fdc41".into()
            )))
        );
    }

    #[test]
    fn agent_onboarding_is_a_topic_route_with_a_canonical_legacy_alias() {
        for url in ["vmux://start/onboarding/agent", "vmux://sessions/setup"] {
            let route = Route::try_from(url).expect("agent setup route");
            assert_eq!(route, Route::Setup);
            assert_eq!(
                String::from(SessionRouteUrl(&route, "vmux")),
                "vmux://start/onboarding/agent"
            );
            assert_eq!(
                Option::<String>::from(SessionManagerFilter(SessionManagerRoute(url), "agent")),
                None
            );
        }
        for url in [
            "vmux://start/",
            "vmux://start/onboarding",
            "vmux://start/onboarding/project",
            "vmux://start/onboarding/agent/extra",
            "vmux://start/onboarding/agent?session=other",
            "vmux://start/onboarding/agent#step",
        ] {
            assert_eq!(Route::try_from(url).ok(), None, "{url}");
        }
    }

    #[test]
    fn pending_provider_routes_preserve_encoded_identity_and_reject_missing_source() {
        let route = Route::Provider {
            kind: "acp:codex test".into(),
            sid: "thread/name?part#one".into(),
        };
        assert_eq!(
            Route::try_from(String::from(SessionRouteUrl(&route, "vmux")).as_str()).ok(),
            Some(route)
        );
        assert_eq!(
            Route::try_from("vmux://sessions/resume/acp:/thread").ok(),
            None
        );
        assert_eq!(
            Route::try_from("vmux://sessions/resume/codex/thread").ok(),
            None
        );
        assert_eq!(
            Route::try_from("vmux://sessions/resume/acp:codex/").ok(),
            None
        );
    }

    #[test]
    fn manager_agent_is_transient_creation_context() {
        let agent = AgentId("claude acp".into());
        let url = String::from(AgentManagerRoute {
            scheme: "vmux",
            agent: agent.as_ref(),
        });

        assert_eq!(url, "vmux://sessions/inbox?agent=claude+acp");
        assert_eq!(
            Option::<String>::from(SessionManagerFilter(SessionManagerRoute(&url), "agent"))
                .map(AgentId),
            Some(AgentId("claude acp".into()))
        );
        assert_eq!(Route::try_from(url.as_str()).ok(), Some(Route::Manager));
        assert_eq!(
            Option::<String>::from(SessionManagerFilter(
                SessionManagerRoute("vmux://sessions/session-1"),
                "agent",
            )),
            None
        );
    }

    #[test]
    fn rejects_agent_and_provider_session_segments() {
        assert_eq!(Route::try_from("vmux://agent/codex").ok(), None);
        assert_eq!(
            Route::try_from("vmux://sessions/codex/acp-session").ok(),
            None
        );
        assert_eq!(Route::try_from("vmux://sessions/a/b/c").ok(), None);
    }

    #[test]
    fn session_ids_round_trip_as_one_encoded_segment() {
        let id = SessionId("task/name?draft#1".into());
        let url = String::from(SessionRouteUrl(&Route::Session(id.clone()), "vmux"));

        assert_eq!(Route::try_from(url.as_str()).ok(), Some(Route::Session(id)));
        assert!(!url.contains("?draft"));
        assert!(!url.contains("#1"));
    }

    #[test]
    fn rejects_legacy_agent_urls_in_persisted_state() {
        assert!(bool::from(SessionManagerRoute(
            r#""vmux_header::system::PageMetadata": (
                url: "vmux://agent/codex/session-1",
            ),"#
        )));
    }

    #[test]
    fn persisted_text_outside_page_metadata_does_not_reject_the_store() {
        assert!(!bool::from(SessionManagerRoute(
            r#""vmux_ecs::Description": ("see vmux://agent/codex/session-1"),"#
        )));
    }

    #[test]
    fn rejects_only_malformed_session_page_urls() {
        assert!(bool::from(SessionManagerRoute(
            r#""vmux_header::system::PageMetadata": (
                url: "vmux://sessions/a/b",
            ),"#
        )));
        assert!(!bool::from(SessionManagerRoute(
            r#""vmux_header::system::PageMetadata": (
                url: "vmux://sessions/task%2Fname",
            ),"#
        )));
    }
}
