pub use crate::page_metadata::ActiveTask;

use std::str::FromStr;

use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use url::{Url, form_urlencoded};

use super::SessionId;

const RESERVED_SCHEMES: &[&str] = &[
    "http",
    "https",
    "ws",
    "wss",
    "ftp",
    "file",
    "data",
    "mailto",
    "about",
    "blob",
    "javascript",
];

struct CustomScheme<'a>(&'a str);

impl TryFrom<CustomScheme<'_>> for String {
    type Error = ();

    fn try_from(value: CustomScheme<'_>) -> Result<Self, Self::Error> {
        let scheme = value.0.trim().to_ascii_lowercase();
        let mut bytes = scheme.bytes();
        let valid = bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic())
            && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
            && !RESERVED_SCHEMES.contains(&scheme.as_str());
        valid.then_some(scheme).ok_or(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionRoute {
    Manager,
    Setup,
    Session(SessionId),
    Provider { kind: String, sid: String },
}

impl SessionRoute {
    pub const SETUP_ROUTE: &'static str = "start/onboarding/agent";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgentManagerRoute<'a> {
    pub scheme: &'a str,
    pub agent: &'a str,
}

impl From<AgentManagerRoute<'_>> for String {
    fn from(input: AgentManagerRoute<'_>) -> Self {
        let query = form_urlencoded::Serializer::new(Self::new())
            .append_pair("agent", input.agent)
            .finish();
        format!(
            "{}?{query}",
            Self::from(SessionRouteUrl(&SessionRoute::Manager, input.scheme))
        )
    }
}

impl FromStr for SessionRoute {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::try_from(value)
    }
}

impl TryFrom<&str> for SessionRoute {
    type Error = ();

    fn try_from(input: &str) -> Result<Self, Self::Error> {
        let parsed = Url::parse(input.trim()).map_err(|_| ())?;
        String::try_from(CustomScheme(parsed.scheme()))?;
        if !parsed.username().is_empty() || parsed.password().is_some() || parsed.port().is_some() {
            return Err(());
        }
        let host = parsed.host_str().ok_or(())?;
        let segments = parsed
            .path()
            .split('/')
            .filter(|segment| !segment.is_empty())
            .collect::<Vec<_>>();
        if host.eq_ignore_ascii_case("start") {
            return match segments.as_slice() {
                ["onboarding", "agent"]
                    if parsed.fragment().is_none()
                        && (parsed.query().is_none()
                            || AgentSetupRoute::try_from(input).is_ok()) =>
                {
                    Ok(Self::Setup)
                }
                _ => Err(()),
            };
        }
        if !host.eq_ignore_ascii_case("sessions") {
            return Err(());
        }
        match segments.as_slice() {
            [] | ["inbox"] => Ok(Self::Manager),
            ["setup"] if parsed.query().is_none() && parsed.fragment().is_none() => Ok(Self::Setup),
            [id] if parsed.query().is_none() && parsed.fragment().is_none() => {
                let id = percent_decode_str(id).decode_utf8().map_err(|_| ())?;
                if let Some(source) = id.strip_prefix("resume/") {
                    let (kind, sid) = source.split_once('/').ok_or(())?;
                    let kind = percent_decode_str(kind)
                        .decode_utf8()
                        .map_err(|_| ())?
                        .into_owned();
                    let sid = percent_decode_str(sid)
                        .decode_utf8()
                        .map_err(|_| ())?
                        .into_owned();
                    if !kind.starts_with("acp:")
                        || kind.len() <= 4
                        || sid.is_empty()
                        || sid.len() > 256
                        || sid.chars().any(char::is_control)
                    {
                        return Err(());
                    }
                    return Ok(Self::Provider { kind, sid });
                }
                (!id.is_empty())
                    .then(|| Self::Session(SessionId(id.into_owned())))
                    .ok_or(())
            }
            _ => Err(()),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SessionRouteUrl<'a>(pub &'a SessionRoute, pub &'a str);

impl From<SessionRouteUrl<'_>> for String {
    fn from(input: SessionRouteUrl<'_>) -> Self {
        let SessionRouteUrl(route, scheme) = input;
        let scheme = scheme.trim().to_ascii_lowercase();
        match route {
            SessionRoute::Manager => format!("{scheme}://sessions/inbox"),
            SessionRoute::Setup => format!("{scheme}://{}", SessionRoute::SETUP_ROUTE),
            SessionRoute::Session(id) => {
                if let Ok(mut url) = Url::parse(&format!("{scheme}://sessions/")) {
                    if let Ok(mut segments) = url.path_segments_mut() {
                        segments.push(&id.0);
                    } else {
                        return format!("{scheme}://sessions/{}", id.0);
                    }
                    return url.into();
                }
                format!("{scheme}://sessions/{}", id.0)
            }
            SessionRoute::Provider { kind, sid } => {
                let kind = utf8_percent_encode(kind, NON_ALPHANUMERIC);
                let sid = utf8_percent_encode(sid, NON_ALPHANUMERIC);
                let segment = format!("resume/{kind}/{sid}");
                if let Ok(mut url) = Url::parse(&format!("{scheme}://sessions/")) {
                    if let Ok(mut segments) = url.path_segments_mut() {
                        segments.push(&segment);
                    } else {
                        return format!("{scheme}://sessions/{segment}");
                    }
                    return url.into();
                }
                format!("{scheme}://sessions/{segment}")
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SessionManagerRoute<'a>(pub &'a str);

#[derive(Clone, Copy, Debug)]
pub struct SessionManagerFilter<'a>(pub SessionManagerRoute<'a>, pub &'a str);

impl From<SessionManagerFilter<'_>> for Option<String> {
    fn from(input: SessionManagerFilter<'_>) -> Self {
        let SessionManagerFilter(route, key) = input;
        if SessionRoute::try_from(route.0).ok() != Some(SessionRoute::Manager) {
            return None;
        }
        let parsed = Url::parse(route.0.trim()).ok()?;
        for (name, value) in form_urlencoded::parse(parsed.query()?.as_bytes()) {
            if name == key && !value.is_empty() {
                return Some(value.into_owned());
            }
        }
        None
    }
}

impl From<SessionManagerRoute<'_>> for Option<String> {
    fn from(route: SessionManagerRoute<'_>) -> Self {
        if SessionRoute::try_from(route.0).ok() != Some(SessionRoute::Manager) {
            return None;
        }
        let mut url = Url::parse(route.0.trim()).ok()?;
        url.set_path("/inbox");
        Some(url.into())
    }
}

impl From<SessionManagerRoute<'_>> for bool {
    fn from(route: SessionManagerRoute<'_>) -> Self {
        let mut in_page_metadata = false;
        for line in route.0.lines() {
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
                && let Some((scheme, rest)) = url.split_once("://")
                && String::try_from(CustomScheme(scheme)).is_ok()
                && (rest.starts_with("agent")
                    || (rest.starts_with("sessions") && SessionRoute::try_from(url).is_err()))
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

impl FromStr for AgentSetupRoute {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::try_from(value)
    }
}

impl TryFrom<&str> for AgentSetupRoute {
    type Error = ();

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let parsed = Url::parse(value.trim()).map_err(|_| ())?;
        String::try_from(CustomScheme(parsed.scheme()))?;
        if !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.port().is_some()
            || !parsed
                .host_str()
                .is_some_and(|host| host.eq_ignore_ascii_case("start"))
            || parsed
                .path()
                .split('/')
                .filter(|segment| !segment.is_empty())
                .collect::<Vec<_>>()
                != ["onboarding", "agent"]
            || parsed.fragment().is_some()
        {
            return Err(());
        }
        let mut fields = form_urlencoded::parse(parsed.query().ok_or(())?.as_bytes());
        let (name, agent) = fields.next().ok_or(())?;
        if name != "agent"
            || fields.next().is_some()
            || agent.is_empty()
            || agent.len() > 256
            || agent.chars().any(char::is_control)
        {
            return Err(());
        }
        Ok(Self(agent.into_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_route_parses_manager_setup_session_and_provider_urls() {
        for scheme in ["vmux", "app"] {
            assert_eq!(
                SessionRoute::try_from(format!("{scheme}://sessions/").as_str()).ok(),
                Some(SessionRoute::Manager)
            );
            assert_eq!(
                SessionRoute::try_from(format!("{scheme}://sessions/inbox").as_str()).ok(),
                Some(SessionRoute::Manager)
            );
            assert_eq!(
                SessionRoute::try_from(format!("{scheme}://start/onboarding/agent").as_str()).ok(),
                Some(SessionRoute::Setup)
            );
            assert_eq!(
                SessionRoute::try_from(format!("{scheme}://sessions/setup").as_str()).ok(),
                Some(SessionRoute::Setup)
            );
            assert_eq!(
                SessionRoute::try_from(
                    format!("{scheme}://sessions/task%2Fname%3Fdraft%231").as_str()
                )
                .ok(),
                Some(SessionRoute::Session(SessionId("task/name?draft#1".into())))
            );
            assert_eq!(
                SessionRoute::try_from(
                    format!("{scheme}://sessions/resume%2Facp%253Acodex%2Fthread%252F1").as_str()
                )
                .ok(),
                Some(SessionRoute::Provider {
                    kind: "acp:codex".into(),
                    sid: "thread/1".into(),
                })
            );
            assert_eq!(
                SessionRoute::try_from(format!("{scheme}://sessions/a/b").as_str()).ok(),
                None
            );
            assert_eq!(
                SessionRoute::try_from(format!("{scheme}://sessions/%FF").as_str()).ok(),
                None
            );
        }
        assert_eq!(SessionRoute::try_from("https://sessions/inbox").ok(), None);
    }

    #[test]
    fn agent_setup_urls_keep_agent_identifiers_inside_one_query_value() {
        let id = "agent/with?query&setup=0#fragment";
        for scheme in ["vmux", "app"] {
            let mut url = Url::parse(&format!("{scheme}://{}", SessionRoute::SETUP_ROUTE)).unwrap();
            url.query_pairs_mut().append_pair("agent", id);
            let value = url.to_string();
            assert_eq!(url.scheme(), scheme);
            assert_eq!(url.host_str(), Some("start"));
            assert_eq!(url.path(), "/onboarding/agent");
            assert_eq!(
                url.query_pairs().collect::<Vec<_>>(),
                [("agent".into(), id.into())]
            );
            assert!(url.fragment().is_none());
            assert_eq!(
                AgentSetupRoute::try_from(value.as_str()).ok(),
                Some(AgentSetupRoute(id.into()))
            );
        }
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
            assert!(AgentSetupRoute::try_from(value).is_err(), "{value}");
        }
        let value = format!(
            "vmux://{}?agent={}",
            SessionRoute::SETUP_ROUTE,
            "a".repeat(257)
        );
        assert!(AgentSetupRoute::try_from(value.as_str()).is_err());
    }
}
