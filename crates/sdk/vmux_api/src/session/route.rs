pub use crate::page_metadata::ActiveTask;

use super::SessionId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionRoute {
    Manager,
    Setup,
    Session(SessionId),
    Provider { kind: String, sid: String },
}

impl SessionRoute {
    pub const SETUP_URL: &'static str = "vmux://start/onboarding/agent";

    pub fn parse(url: &str) -> Option<Self> {
        SessionRouteCodec(url).parse()
    }

    pub fn url(&self) -> String {
        SessionRouteUrl(self).format()
    }

    pub fn manager_url(value: &str) -> Option<String> {
        SessionManagerRoute(value).canonical_url()
    }

    pub fn manager_filter(url: &str, key: &str) -> Option<String> {
        SessionManagerRoute(url).filter(key)
    }

    pub fn manager_for_agent(agent: impl AsRef<str>) -> String {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("agent", agent.as_ref())
            .finish();
        format!("{}?{query}", Self::Manager.url())
    }

    pub fn manager_for_project(project: &str, status: &str) -> String {
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        if !project.is_empty() {
            query.append_pair("project", project);
        }
        if !status.is_empty() {
            query.append_pair("status", status);
        }
        let query = query.finish();
        if query.is_empty() {
            return Self::Manager.url();
        }
        format!("{}?{query}", Self::Manager.url())
    }

    pub fn requested_agent_id(url: &str) -> Option<String> {
        if Self::parse(url) != Some(Self::Manager) {
            return None;
        }
        let route = crate::VmuxRoute::parse(url)?;
        url::form_urlencoded::parse(route.query()?.as_bytes()).find_map(|(key, value)| {
            (key == "agent" && !value.is_empty()).then(|| value.into_owned())
        })
    }
}

struct SessionRouteCodec<'a>(&'a str);

impl SessionRouteCodec<'_> {
    fn parse(self) -> Option<SessionRoute> {
        let route = crate::VmuxRoute::parse(self.0)?;
        if route.is_host("start") {
            let segments = route.path_segments().collect::<Vec<_>>();
            return match segments.as_slice() {
                ["onboarding", "agent"]
                    if route.fragment().is_none()
                        && (route.query().is_none()
                            || AgentSetupRoute::parse(self.0).is_some()) =>
                {
                    Some(SessionRoute::Setup)
                }
                _ => None,
            };
        }
        if !route.is_host("sessions") {
            return None;
        }
        let segments = route.path_segments().collect::<Vec<_>>();
        match segments.as_slice() {
            [] | ["inbox"] => Some(SessionRoute::Manager),
            ["setup"] if route.query().is_none() && route.fragment().is_none() => {
                Some(SessionRoute::Setup)
            }
            [id] if route.query().is_none() && route.fragment().is_none() => {
                let id = percent_encoding::percent_decode_str(id)
                    .decode_utf8()
                    .ok()?;
                if let Some(source) = id.strip_prefix("resume/") {
                    let (kind, sid) = source.split_once('/')?;
                    let kind = percent_encoding::percent_decode_str(kind)
                        .decode_utf8()
                        .ok()?
                        .into_owned();
                    let sid = percent_encoding::percent_decode_str(sid)
                        .decode_utf8()
                        .ok()?
                        .into_owned();
                    if !kind.starts_with("acp:")
                        || kind.len() <= 4
                        || sid.is_empty()
                        || sid.len() > 256
                        || sid.chars().any(char::is_control)
                    {
                        return None;
                    }
                    return Some(SessionRoute::Provider { kind, sid });
                }
                (!id.is_empty()).then(|| SessionRoute::Session(SessionId(id.into_owned())))
            }
            _ => None,
        }
    }
}

struct SessionRouteUrl<'a>(&'a SessionRoute);

impl SessionRouteUrl<'_> {
    fn format(self) -> String {
        match self.0 {
            SessionRoute::Manager => "vmux://sessions/inbox".to_string(),
            SessionRoute::Setup => SessionRoute::SETUP_URL.to_string(),
            SessionRoute::Session(id) => {
                let mut url = url::Url::parse("vmux://sessions/")
                    .expect("static Session route must be valid");
                url.path_segments_mut()
                    .expect("Session route must support path segments")
                    .push(&id.0);
                url.into()
            }
            SessionRoute::Provider { kind, sid } => {
                let kind =
                    percent_encoding::utf8_percent_encode(kind, percent_encoding::NON_ALPHANUMERIC);
                let sid =
                    percent_encoding::utf8_percent_encode(sid, percent_encoding::NON_ALPHANUMERIC);
                let mut url = url::Url::parse("vmux://sessions/")
                    .expect("static provider route must be valid");
                url.path_segments_mut()
                    .expect("provider route must support path segments")
                    .push(&format!("resume/{kind}/{sid}"));
                url.into()
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SessionManagerRoute<'a>(pub &'a str);

impl SessionManagerRoute<'_> {
    pub fn canonical_url(self) -> Option<String> {
        if SessionRoute::parse(self.0) != Some(SessionRoute::Manager) {
            return None;
        }
        let mut url = url::Url::parse(self.0).ok()?;
        url.set_path("/inbox");
        Some(url.into())
    }

    pub fn filter(self, key: &str) -> Option<String> {
        if SessionRoute::parse(self.0) != Some(SessionRoute::Manager) {
            return None;
        }
        let route = crate::VmuxRoute::parse(self.0)?;
        for (name, value) in url::form_urlencoded::parse(route.query()?.as_bytes()) {
            if name == key && !value.is_empty() {
                return Some(value.into_owned());
            }
        }
        None
    }

    pub fn rejects_persisted_store(body: &str) -> bool {
        let mut in_page_metadata = false;
        for line in body.lines() {
            let line = line.trim();
            if line.starts_with("\"vmux_header::system::PageMetadata\":") {
                in_page_metadata = true;
                continue;
            }
            if !in_page_metadata {
                continue;
            }
            if let Some(value) = line.strip_prefix("url: \"")
                && let Some((url, _)) = value.split_once('"')
                && (url.starts_with("vmux://agent")
                    || (url.starts_with("vmux://sessions") && SessionRoute::parse(url).is_none()))
            {
                return true;
            }
            if line == ")," {
                in_page_metadata = false;
            }
        }
        false
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentSetupRoute(pub String);

impl AgentSetupRoute {
    pub fn parse(value: &str) -> Option<Self> {
        let route = crate::VmuxRoute::parse(value)?;
        if !route.is_host("start")
            || route.path_segments().collect::<Vec<_>>() != ["onboarding", "agent"]
            || route.fragment().is_some()
        {
            return None;
        }
        let mut fields = url::form_urlencoded::parse(route.query()?.as_bytes());
        let (name, agent) = fields.next()?;
        if name != "agent"
            || fields.next().is_some()
            || agent.is_empty()
            || agent.len() > 256
            || agent.chars().any(char::is_control)
        {
            return None;
        }
        Some(Self(agent.into_owned()))
    }

    pub fn url(&self) -> String {
        let mut url = url::Url::parse("vmux://start/onboarding/agent").expect("static setup URL");
        url.query_pairs_mut().append_pair("agent", &self.0);
        url.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_route_parses_manager_setup_session_and_provider_urls() {
        assert_eq!(
            SessionRoute::parse("vmux://sessions/"),
            Some(SessionRoute::Manager)
        );
        assert_eq!(
            SessionRoute::parse("vmux://sessions/inbox"),
            Some(SessionRoute::Manager)
        );
        assert_eq!(
            SessionRoute::parse("vmux://start/onboarding/agent"),
            Some(SessionRoute::Setup)
        );
        assert_eq!(
            SessionRoute::parse("vmux://sessions/setup"),
            Some(SessionRoute::Setup)
        );
        assert_eq!(
            SessionRoute::parse("vmux://sessions/task%2Fname%3Fdraft%231"),
            Some(SessionRoute::Session(SessionId("task/name?draft#1".into())))
        );
        assert_eq!(
            SessionRoute::parse("vmux://sessions/resume%2Facp%253Acodex%2Fthread%252F1"),
            Some(SessionRoute::Provider {
                kind: "acp:codex".into(),
                sid: "thread/1".into(),
            })
        );
        assert_eq!(SessionRoute::parse("vmux://sessions/a/b"), None);
        assert_eq!(SessionRoute::parse("vmux://sessions/%FF"), None);
    }

    #[test]
    fn agent_setup_urls_keep_agent_identifiers_inside_one_query_value() {
        let id = "agent/with?query&setup=0#fragment";
        let value = AgentSetupRoute(id.into()).url();
        let url = url::Url::parse(&value).unwrap();
        assert_eq!(url.scheme(), "vmux");
        assert_eq!(url.host_str(), Some("start"));
        assert_eq!(url.path(), "/onboarding/agent");
        assert_eq!(
            url.query_pairs().collect::<Vec<_>>(),
            [("agent".into(), id.into())]
        );
        assert!(url.fragment().is_none());
        assert_eq!(
            AgentSetupRoute::parse(&value),
            Some(AgentSetupRoute(id.into()))
        );
    }

    #[test]
    fn agent_setup_routes_reject_ambiguous_or_unbounded_selection() {
        for value in [
            "https://start/onboarding/agent?agent=codex",
            "vmux://sessions/inbox?agent=codex",
            "vmux://start/onboarding/agent",
            "vmux://start/onboarding/agent?agent=",
            "vmux://start/onboarding/agent?agent=codex&agent=claude",
            "vmux://start/onboarding/agent?agent=codex&other=value",
            "vmux://start/onboarding/agent?agent=codex#other",
            "vmux://start/onboarding/agent?agent=%00",
        ] {
            assert!(AgentSetupRoute::parse(value).is_none(), "{value}");
        }
        let value = AgentSetupRoute("a".repeat(257)).url();
        assert!(AgentSetupRoute::parse(&value).is_none());
    }
}
