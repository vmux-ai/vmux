use vmux_api::VmuxRoute;
#[cfg(feature = "host")]
use vmux_tool::state::ToolsNavigateRequest;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ToolRoute(String);

impl ToolRoute {
    #[cfg(test)]
    pub(crate) fn named(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    #[cfg(feature = "host")]
    pub(crate) fn from_request(request: &ToolsNavigateRequest) -> Option<Self> {
        Self::parse(&request.url)
    }

    pub(crate) fn parse(url: &str) -> Option<Self> {
        let root = VmuxRoute::parse(VmuxRoute::TOOLS_ROOT)?;
        let route = VmuxRoute::parse(url)?.canonicalized();
        if route.host() != root.host() || route.query().is_some() || route.fragment().is_some() {
            return None;
        }
        Some(Self(
            route.path_segments().next().unwrap_or_default().to_string(),
        ))
    }

    pub(crate) fn id(&self) -> &str {
        self.0.as_str()
    }

    #[cfg(any(feature = "host", test))]
    pub(crate) fn url(&self) -> String {
        format!("{}{}", VmuxRoute::TOOLS_ROOT, self.id())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_are_derived_from_the_tool_root() {
        assert_eq!(
            ToolRoute::parse(VmuxRoute::TOOLS_ROOT),
            Some(ToolRoute::named("acp"))
        );
        assert_eq!(
            ToolRoute::parse("vmux://tools/lsp").map(|route| route.url()),
            Some("vmux://tools/lsp".to_string())
        );
        assert_eq!(
            ToolRoute::parse("vmux://connectors/").map(|route| route.url()),
            Some("vmux://tools/connectors".to_string())
        );
        assert_eq!(ToolRoute::parse("vmux://settings/"), None);
    }
}
