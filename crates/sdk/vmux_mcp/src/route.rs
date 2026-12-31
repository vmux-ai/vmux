use vmux_api::{CanonicalRoute, VmuxRoute};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ToolRoute(pub(crate) String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InvalidToolRoute;

impl TryFrom<&str> for ToolRoute {
    type Error = InvalidToolRoute;

    fn try_from(url: &str) -> Result<Self, Self::Error> {
        let root = VmuxRoute::try_from(VmuxRoute::TOOLS_ROOT).map_err(|_| InvalidToolRoute)?;
        let route = VmuxRoute::from(CanonicalRoute(
            &VmuxRoute::try_from(url).map_err(|_| InvalidToolRoute)?,
        ));
        if route.as_ref().host_str() != root.as_ref().host_str()
            || route.as_ref().query().is_some()
            || route.as_ref().fragment().is_some()
        {
            return Err(InvalidToolRoute);
        }
        Ok(Self(
            Vec::<&str>::from(&route)
                .first()
                .copied()
                .unwrap_or_default()
                .to_string(),
        ))
    }
}

impl AsRef<str> for ToolRoute {
    fn as_ref(&self) -> &str {
        self.0.as_str()
    }
}

#[cfg(any(feature = "host", test))]
impl From<&ToolRoute> for String {
    fn from(route: &ToolRoute) -> Self {
        format!("{}{}", VmuxRoute::TOOLS_ROOT, route.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_are_derived_from_the_tool_root() {
        assert_eq!(
            ToolRoute::try_from(VmuxRoute::TOOLS_ROOT),
            Ok(ToolRoute("acp".into()))
        );
        assert_eq!(
            ToolRoute::try_from("vmux://tools/lsp")
                .ok()
                .map(|route| String::from(&route)),
            Some("vmux://tools/lsp".to_string())
        );
        assert_eq!(
            ToolRoute::try_from("vmux://connectors/")
                .ok()
                .map(|route| String::from(&route)),
            Some("vmux://tools/connectors".to_string())
        );
        assert_eq!(
            ToolRoute::try_from("vmux://settings/"),
            Err(InvalidToolRoute)
        );
    }
}
