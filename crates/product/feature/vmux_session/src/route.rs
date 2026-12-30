pub use vmux_contract::session::{Route, SETUP_URL, SessionManagerRoute};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AgentId, SessionId};

    #[test]
    fn setup_is_a_dedicated_route_without_collection_filters() {
        let url = Route::Setup.url("vmux");
        assert_eq!(Route::parse(&url), Some(Route::Setup));
        assert_eq!(Option::<String>::from(SessionManagerRoute(&url)), None);
        assert_eq!(Route::requested_agent_id(&url), None);
        assert_eq!(Route::parse("vmux://sessions/setup?agent=codex"), None);
        assert_eq!(Route::parse("vmux://sessions/setup#agent"), None);
    }

    #[test]
    fn inbox_is_a_collection_and_canonicalization_preserves_filter_context() {
        assert_eq!(Route::parse("vmux://sessions/inbox"), Some(Route::Manager));
        let url = Option::<String>::from(SessionManagerRoute(
            "vmux://sessions/?project=%2Fwork%2Fa&agent=codex",
        ))
        .unwrap();
        assert_eq!(url, "vmux://sessions/inbox?project=%2Fwork%2Fa&agent=codex");
        assert_eq!(
            SessionManagerRoute(&url).filter("project").as_deref(),
            Some("/work/a")
        );
        assert_eq!(
            Route::requested_agent_id(&url).map(AgentId),
            Some(AgentId("codex".into()))
        );
    }

    #[test]
    fn project_session_links_round_trip_paths_and_activity_filters() {
        let path = "/work/a project/#draft+one";
        let url = format!(
            "{}?project=%2Fwork%2Fa+project%2F%23draft%2Bone&status=current",
            Route::Manager.url("vmux")
        );
        assert_eq!(Route::parse(&url), Some(Route::Manager));
        assert_eq!(
            SessionManagerRoute(&url).filter("project").as_deref(),
            Some(path)
        );
        assert_eq!(
            SessionManagerRoute(&url).filter("status").as_deref(),
            Some("current")
        );
        assert_eq!(
            SessionManagerRoute("vmux://sessions/session-1?project=a").filter("project"),
            None
        );
    }

    #[test]
    fn parses_manager_and_session_routes() {
        assert_eq!(Route::parse("vmux://sessions/"), Some(Route::Manager));
        assert_eq!(
            Route::parse("vmux://sessions/01a0fc43-68f9-7121-a388-59e1891fdc41"),
            Some(Route::Session(SessionId(
                "01a0fc43-68f9-7121-a388-59e1891fdc41".into()
            )))
        );
    }

    #[test]
    fn agent_onboarding_is_a_topic_route_with_a_canonical_legacy_alias() {
        for url in ["vmux://start/onboarding/agent", "vmux://sessions/setup"] {
            let route = Route::parse(url).expect("agent setup route");
            assert_eq!(route, Route::Setup);
            assert_eq!(route.url("vmux"), "vmux://start/onboarding/agent");
            assert_eq!(Route::requested_agent_id(url), None);
        }
        for url in [
            "vmux://start/",
            "vmux://start/onboarding",
            "vmux://start/onboarding/project",
            "vmux://start/onboarding/agent/extra",
            "vmux://start/onboarding/agent?session=other",
            "vmux://start/onboarding/agent#step",
        ] {
            assert_eq!(Route::parse(url), None, "{url}");
        }
    }

    #[test]
    fn pending_provider_routes_preserve_encoded_identity_and_reject_missing_source() {
        let route = Route::Provider {
            kind: "acp:codex test".into(),
            sid: "thread/name?part#one".into(),
        };
        assert_eq!(Route::parse(&route.url("vmux")), Some(route));
        assert_eq!(Route::parse("vmux://sessions/resume/acp:/thread"), None);
        assert_eq!(Route::parse("vmux://sessions/resume/codex/thread"), None);
        assert_eq!(Route::parse("vmux://sessions/resume/acp:codex/"), None);
    }

    #[test]
    fn manager_agent_is_transient_creation_context() {
        let url = Route::manager_for_agent("vmux", AgentId("claude acp".into()));

        assert_eq!(url, "vmux://sessions/inbox?agent=claude+acp");
        assert_eq!(
            Route::requested_agent_id(&url).map(AgentId),
            Some(AgentId("claude acp".into()))
        );
        assert_eq!(Route::parse(&url), Some(Route::Manager));
        assert_eq!(Route::requested_agent_id("vmux://sessions/session-1"), None);
    }

    #[test]
    fn rejects_agent_and_provider_session_segments() {
        assert_eq!(Route::parse("vmux://agent/codex"), None);
        assert_eq!(Route::parse("vmux://sessions/codex/acp-session"), None);
        assert_eq!(Route::parse("vmux://sessions/a/b/c"), None);
    }

    #[test]
    fn session_ids_round_trip_as_one_encoded_segment() {
        let id = SessionId("task/name?draft#1".into());
        let url = Route::Session(id.clone()).url("vmux");

        assert_eq!(Route::parse(&url), Some(Route::Session(id)));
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
