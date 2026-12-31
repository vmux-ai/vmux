use std::env::consts;
use std::str::FromStr;

#[cfg(test)]
use super::registry::RegistryAgent;
use super::registry::{BinaryTarget, Distribution, Registry, Runtime};

impl FromStr for Registry {
    type Err = String;

    fn from_str(json: &str) -> Result<Self, Self::Err> {
        serde_json::from_str(json).map_err(|error| format!("acp registry: parse failed: {error}"))
    }
}

impl<'a> From<&'a Distribution> for Option<&'a BinaryTarget> {
    fn from(distribution: &'a Distribution) -> Self {
        let target = match (consts::OS, consts::ARCH) {
            ("macos", "aarch64") => "darwin-aarch64",
            ("macos", "x86_64") => "darwin-x86_64",
            ("linux", "aarch64") => "linux-aarch64",
            ("linux", "x86_64") => "linux-x86_64",
            ("windows", "aarch64") => "windows-aarch64",
            ("windows", "x86_64") => "windows-x86_64",
            _ => return None,
        };
        distribution.binary.as_ref()?.get(target)
    }
}

impl From<&Distribution> for bool {
    fn from(distribution: &Distribution) -> Self {
        Option::<&BinaryTarget>::from(distribution).is_some()
            || distribution.npx.is_some()
            || distribution.uvx.is_some()
    }
}

impl From<&Distribution> for Runtime {
    fn from(distribution: &Distribution) -> Self {
        if Option::<&BinaryTarget>::from(distribution).is_some() {
            Self::None
        } else if distribution.npx.is_some() {
            Self::Node
        } else if distribution.uvx.is_some() {
            Self::Uv
        } else {
            Self::None
        }
    }
}

#[cfg(test)]
impl Distribution {
    pub fn host_target() -> Option<&'static str> {
        match (consts::OS, consts::ARCH) {
            ("macos", "aarch64") => Some("darwin-aarch64"),
            ("macos", "x86_64") => Some("darwin-x86_64"),
            ("linux", "aarch64") => Some("linux-aarch64"),
            ("linux", "x86_64") => Some("linux-x86_64"),
            ("windows", "aarch64") => Some("windows-aarch64"),
            ("windows", "x86_64") => Some("windows-x86_64"),
            _ => None,
        }
    }
}

#[cfg(test)]
impl RegistryAgent {
    pub(crate) fn test(id: &str, name: &str, icon: Option<&str>) -> Self {
        Self {
            id: id.to_string(),
            name: name.to_string(),
            version: None,
            description: None,
            icon: icon.map(str::to_string),
            distribution: Default::default(),
        }
    }
}
