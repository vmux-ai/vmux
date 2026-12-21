use super::SessionId;

#[vmux_api::contract(Default, Eq)]
pub struct ActiveTask {
    pub name: String,
    pub description: String,
    pub stage: String,
    pub stage_name: String,
    pub runtime: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionRoute {
    Manager,
    Setup,
    Session(SessionId),
    Provider { kind: String, sid: String },
}

impl SessionRoute {
    pub fn parse(url: &str) -> Option<Self> {
        let route = crate::VmuxRoute::parse(url)?;
        if route.is_host("start") {
            let segments = route.path_segments().collect::<Vec<_>>();
            return match segments.as_slice() {
                ["onboarding", "agent"]
                    if route.fragment().is_none()
                        && (route.query().is_none() || AgentSetupRoute::parse(url).is_some()) =>
                {
                    Some(Self::Setup)
                }
                _ => None,
            };
        }
        if !route.is_host("sessions") {
            return None;
        }
        let segments = route.path_segments().collect::<Vec<_>>();
        match segments.as_slice() {
            [] | ["inbox"] => Some(Self::Manager),
            ["setup"] if route.query().is_none() && route.fragment().is_none() => Some(Self::Setup),
            [id] if route.query().is_none() && route.fragment().is_none() => {
                let id = Self::percent_decode_utf8(id)?;
                if let Some(source) = id.strip_prefix("resume/") {
                    let (kind, sid) = source.split_once('/')?;
                    let kind = Self::percent_decode_utf8(kind)?;
                    let sid = Self::percent_decode_utf8(sid)?;
                    if !kind.starts_with("acp:")
                        || kind.len() <= 4
                        || sid.is_empty()
                        || sid.len() > 256
                        || sid.chars().any(char::is_control)
                    {
                        return None;
                    }
                    return Some(Self::Provider { kind, sid });
                }
                if id.is_empty() {
                    None
                } else {
                    Some(Self::Session(SessionId(id)))
                }
            }
            _ => None,
        }
    }

    fn percent_decode_utf8(input: &str) -> Option<String> {
        let bytes = input.as_bytes();
        let mut decoded = Vec::with_capacity(bytes.len());
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%'
                && index + 2 < bytes.len()
                && let (Some(hi), Some(lo)) = (
                    Self::hex_nibble(bytes[index + 1]),
                    Self::hex_nibble(bytes[index + 2]),
                )
            {
                decoded.push((hi << 4) | lo);
                index += 3;
                continue;
            }
            decoded.push(bytes[index]);
            index += 1;
        }
        String::from_utf8(decoded).ok()
    }

    fn hex_nibble(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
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
